import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { demo, fixture } from '../../../shell/tests/support/support.js';
import { capturedMail } from '../../../shell/tests/support/mail-support.js';
import {
  INBOX,
  MAIL_TOKEN,
  REPLIES,
  asked,
  delivered,
  email,
  fromSite,
} from '../support/demo-requests.js';

test('a request the site signed is kept once for the platform owners, who are emailed it, say where it stands and delete it', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const owner = await f.client();
  const requests = () => owner.read('/api/platform/demo-requests');
  const now = Math.floor(Date.now() / 1000);

  // Only what the site signed, lately, at the admin's address, is taken.
  const refused = async (sent: unknown, how: Parameters<typeof fromSite>[2]) => {
    const answer = await fromSite(f, sent, how);
    return [answer.status, answer.value.error];
  };
  assert.deepEqual(await refused(asked('a'), { secret: 'another-secret-of-the-same-length-000' }), [
    401,
    'demo_request_unsigned',
  ]);
  assert.deepEqual(await refused(asked('a'), { at: now - 10 * 60 }), [
    401,
    'demo_request_unsigned',
  ]);
  assert.deepEqual(await refused(asked('a'), { headers: f.at(demo.memberDsp) }), [
    404,
    'not_found',
  ]);
  // Signed, a request still holds only what the form allows.
  assert.deepEqual(await refused(asked('a', { email: 'not an address' }), {}), [
    400,
    'invalid_input',
  ]);
  assert.deepEqual(await refused(asked('a', { name: 'Maria\nAlvarez' }), {}), [
    400,
    'invalid_input',
  ]);
  assert.deepEqual(await refused({ ...asked('a'), admin: true }, {}), [400, 'invalid_input']);
  assert.deepEqual(await requests(), []);

  // One the site sends again, as after an answer it never got, is kept once.
  assert.equal((await fromSite(f, asked('a'))).status, 200);
  assert.equal((await fromSite(f, asked('a'))).status, 200);
  assert.equal((await fromSite(f, asked('b', { name: 'Luis Carrasco', message: '' }))).status, 200);
  const [luis, maria] = await requests();
  assert.deepEqual(
    [maria.name, maria.email, maria.dsp, maria.message, maria.status],
    ['Maria Alvarez', 'maria@northline.example', 'Northline Logistics', asked('a').message, 'new'],
  );
  assert.deepEqual([luis.name, luis.message, (await requests()).length], ['Luis Carrasco', '', 2]);
  assert.equal(await owner.read('/api/platform/demo-requests/new'), 2);
  // Each owner is emailed a request once.
  const notices = (await owner.read('/api/platform/mail')).filter(
    (mail: { kind: string }) => mail.kind === 'demo_request',
  );
  assert.deepEqual(
    notices.map((mail: { recipient: string }) => mail.recipient),
    [demo.email, demo.email],
  );

  // Nobody else reads them.
  assert.equal((await f.request('/api/platform/demo-requests')).status, 401);
  const member = await f.client(demo.member);
  assert.equal((await member.get('/api/platform/demo-requests')).status, 403);

  // The owner says where one stands, among the statuses there are.
  const status = (id: string, to: string) =>
    owner.post(`/api/platform/demo-requests/${id}/status`, { status: to });
  assert.equal((await status(maria.id, 'contacted')).status, 200);
  assert.equal((await status(maria.id, 'answered')).status, 400);
  const missing = await status('dmr_none', 'contacted');
  assert.deepEqual([missing.status, missing.value.error], [404, 'demo_request_not_found']);
  assert.deepEqual(
    (await requests()).map((request: { status: string }) => request.status),
    ['new', 'contacted'],
  );
  assert.equal(await owner.read('/api/platform/demo-requests/new'), 1);

  // The owner deletes one: the answer is those left, and it is gone for good.
  const remove = (id: string) => owner.post(`/api/platform/demo-requests/${id}/delete`);
  const left = await remove(luis.id);
  assert.deepEqual(
    [left.status, left.value.map((request: { name: string }) => request.name)],
    [200, ['Maria Alvarez']],
  );
  assert.equal((await remove(luis.id)).status, 404);
  assert.equal(await owner.read('/api/platform/demo-requests/new'), 0);
  // The site sending a deleted one again doesn't bring it back, or email anyone again.
  assert.equal((await fromSite(f, asked('b', { name: 'Luis Carrasco', message: '' }))).status, 200);
  assert.deepEqual(
    (await requests()).map((request: { name: string }) => request.name),
    ['Maria Alvarez'],
  );
  // The deleted one's own notice left the mail log with it.
  assert.equal(
    (await owner.read('/api/platform/mail')).filter(
      (mail: { kind: string }) => mail.kind === 'demo_request',
    ).length,
    notices.length - 1,
  );
});

test('any reply the box takes is sent, however much its characters take once escaped', async (t) => {
  const f = await fixture();
  t.after(f.close);
  const owner = await f.client();
  assert.equal((await fromSite(f, asked('a'))).status, 200);
  const [maria] = await owner.read('/api/platform/demo-requests');
  // 5,000 UTF-16 units of what takes the most bytes as text and HTML both: a character pair, a
  // quote escaped twice, a line break, which is `<br>` too, and a control character.
  for (const text of [
    '😀'.repeat(2500),
    '"'.repeat(5000),
    "'".repeat(5000),
    `x${'\n'.repeat(4998)}x`,
    '\u0001'.repeat(5000),
  ]) {
    const sent = await owner.post(`/api/platform/demo-requests/${maria.id}/reply`, { text });
    assert.equal(sent.status, 200);
    const signed = `${text}\n\nDSPDispatch · dspdispatch.com`;
    await capturedMail(f.root, maria.email, undefined, { text: signed });
  }
});

test('the owner replies to a request by email, and what they answer joins its conversation', async (t) => {
  // The platform knows the token it sends mail through the Worker with, which signs no answer.
  const f = await fixture({ env: { DISPATCH_DEV_MAIL_WORKER_TOKEN: MAIL_TOKEN } });
  t.after(f.close);
  const db = new DatabaseSync(path.join(f.root, 'data/platform/accounts.sqlite'), {
    timeout: 5000,
  });
  t.after(() => db.close());
  db.prepare("UPDATE users SET first_name='Morgan',last_name='Reyes' WHERE email=?").run(
    demo.email,
  );
  const owner = await f.client();
  assert.equal((await fromSite(f, asked('a'))).status, 200);
  assert.equal((await fromSite(f, asked('b', { name: 'Luis Carrasco' }))).status, 200);
  const requests = () => owner.read('/api/platform/demo-requests');
  const waiting = () => owner.read('/api/platform/demo-requests/new');
  const [luis, maria] = await requests();
  assert.equal(maria.heardAt, maria.receivedAt);
  await owner.post(`/api/platform/demo-requests/${luis.id}/status`, { status: 'declined' });
  const conversation = () => owner.read(`/api/platform/demo-requests/${maria.id}/messages`);
  const reply = (text: unknown, id = maria.id) =>
    owner.post(`/api/platform/demo-requests/${id}/reply`, { text });
  assert.deepEqual([(await conversation()).replies, (await conversation()).messages], [true, []]);

  // A reply is something to send, to a request there is.
  assert.equal((await reply('   ')).status, 400);
  assert.equal((await reply(42)).status, 400);
  // One longer than the box takes is too long, counted as the box counts it, in UTF-16 units.
  for (const long of ['x'.repeat(5001), '😀'.repeat(2500) + 'x']) {
    const refused = await reply(long);
    assert.deepEqual([refused.status, refused.value.error], [400, 'demo_reply_too_long']);
  }
  assert.equal((await reply('Hello', 'dmr_none')).status, 404);

  // The first moves a new request on, and goes from the replies address, by the owner's first
  // name and initial, to be answered at an address of the request's own.
  const hello =
    'Hi Maria,\n\nDoes Thursday at 2 PM work? Bring <b>questions</b> & notes.\nSee you.';
  const signed = (text: string) => `${text}\n\nDSPDispatch · dspdispatch.com`;
  const first = await reply(hello);
  assert.equal(first.status, 200);
  const [said] = first.value.conversation.messages;
  assert.deepEqual(
    [said.mine, said.author === first.value.conversation.you, said.body, said.attachments],
    [true, true, hello, 0],
  );
  // A reply of the owner's leaves the requests in their order.
  assert.deepEqual(
    first.value.requests.map((request: { name: string }) => request.name),
    ['Luis Carrasco', 'Maria Alvarez'],
  );
  assert.deepEqual(
    [first.value.requests[1].status, first.value.requests[1].latest, await waiting()],
    [
      'contacted',
      {
        text: 'Hi Maria, Does Thursday at 2 PM work? Bring <b>questions</b> & notes. See you.',
        mine: true,
      },
      0,
    ],
  );
  const sent = (await capturedMail(f.root, asked('a').email)) as unknown as Record<string, string>;
  assert.deepEqual(
    [sent.from, sent.fromName, sent.subject, sent.text, sent.headers],
    [
      REPLIES,
      'Morgan R at DSPDispatch',
      '[Dispatch Dev] Your Dispatch demo request',
      signed(hello),
      undefined,
    ],
  );
  assert.match(sent.replyTo!, /^contact\+[0-9a-f]{20}@dispatch\.test$/);
  // Beside the text, it goes on Dispatch's letterhead: what the owner wrote, escaped, line for
  // line, then the mark, the product's name and its site. Who wrote it is its sender's name alone.
  const html = sent.html!;
  assert(
    html.includes(
      '>Hi Maria,<br><br>Does Thursday at 2 PM work? Bring &lt;b&gt;questions&lt;/b&gt; &amp; notes.<br>See you.</p>',
    ),
  );
  assert(!html.includes('<b>'));
  assert(!html.includes('Morgan R'));
  assert(html.includes(`<img src="${sent.origin}/assets/email-mark.png"`));
  assert(html.includes('>DSPDispatch</span>'));
  assert(html.includes('<a href="https://dspdispatch.com"'));
  assert(html.includes('>dspdispatch.com</a>'));
  // Delivered, the conversation says so.
  const marked = async (at: number) => {
    for (let tries = 0; (await conversation()).messages[at].delivery !== 'sent'; tries++) {
      assert(tries < 100, 'the reply was never marked sent');
      await new Promise((done) => setTimeout(done, 100));
    }
  };
  await marked(0);

  // Their answer, as the mail Worker passes it on: kept once, without what it quotes, unread,
  // and each time it comes forwarded as it came to whoever reads the address, with no email
  // about it to the owners. Its author is who the mail service took it from, whatever its From
  // line says.
  const answer = email(
    'Thursday works. Can my ops manager join?\r\n\r\nOn Tue, Nov 24, 2026 at 1:40 PM Dispatch <contact@dispatch.test> wrote:\r\n> Hi Maria, does Thursday at 2 PM work?',
    'answer-1',
  ).replace('Maria Alvarez <maria@northline.example>', 'Someone Else <someone@elsewhere.example>');
  const mailKinds = async () =>
    (await owner.read('/api/platform/mail')).map((mail: { kind: string }) => mail.kind);
  const mailedBefore = await mailKinds();
  assert.deepEqual(await delivered(f, sent.replyTo!, answer), [INBOX]);
  assert.deepEqual(await delivered(f, sent.replyTo!, answer), [INBOX]);
  assert.deepEqual(await mailKinds(), mailedBefore);
  const theirs = (await conversation()).messages;
  assert.deepEqual(
    theirs
      .slice(1)
      .map((message: Record<string, unknown>) => [
        message.mine,
        message.author,
        message.body,
        message.delivery,
      ]),
    [[false, 'maria@northline.example', 'Thursday works. Can my ops manager join?', 'sent']],
  );
  // Their answer brings the request to the top, as of when they wrote it.
  const [answered, below] = await requests();
  assert.deepEqual(
    [answered.name, below.name, answered.heardAt > answered.receivedAt],
    ['Maria Alvarez', 'Luis Carrasco', true],
  );
  assert.deepEqual(
    [answered.unread, answered.latest, answered.status, await waiting()],
    [true, { text: 'Thursday works. Can my ops manager join?', mine: false }, 'contacted', 1],
  );
  // Read as far as that answer, it no longer waits on the owner. Read only as far as something
  // else, as when another answer came after the page last looked, it still does.
  const read = (through: unknown) =>
    owner.post(`/api/platform/demo-requests/${maria.id}/read`, { through });
  assert.equal((await read(undefined)).status, 400);
  const earlier = await read(theirs[0].id);
  assert.deepEqual([earlier.status, earlier.value[0].unread, await waiting()], [200, true, 1]);
  const through = await read(theirs[1].id);
  assert.deepEqual([through.status, through.value[0].unread, await waiting()], [200, false, 0]);

  // The next reply answers theirs, so mail apps show the two together.
  assert.equal((await reply('Of course, bring them along.')).status, 200);
  const next = (await capturedMail(f.root, asked('a').email, sent.text)) as unknown as Record<
    string,
    unknown
  >;
  assert.deepEqual(
    [next.subject, next.replyTo, next.headers],
    [
      '[Dispatch Dev] Re: Your Dispatch demo request',
      sent.replyTo,
      {
        'In-Reply-To': '<answer-1@northline.example>',
        References: '<answer-1@northline.example>',
      },
    ],
  );
  // After an answer whose ID isn't in the standard form, which the mail Worker wouldn't send a
  // reply naming, the next is sent naming none.
  const odd = email('Thursday it is.', 'answer-odd').replace(
    '<answer-odd@northline.example>',
    'answer-odd@northline.example',
  );
  assert.deepEqual(await delivered(f, sent.replyTo!, odd), [INBOX]);
  assert.equal((await reply('See you Thursday.')).status, 200);
  const after = (await capturedMail(f.root, asked('a').email, undefined, {
    text: signed('See you Thursday.'),
  })) as unknown as Record<string, unknown>;
  assert.deepEqual([after.replyTo, after.headers], [sent.replyTo, undefined]);
  await marked(4);

  // What isn't an answer goes on to whoever reads the address all the same: mail to the address
  // itself, to a token no request has, and what a machine wrote.
  assert.deepEqual(await delivered(f, REPLIES, email('Do you have a brochure?', 'other-1')), [
    INBOX,
  ]);
  const unknown = 'contact+00000000000000000000@dispatch.test';
  assert.deepEqual(await delivered(f, unknown, email('Hello?', 'other-2')), [INBOX]);
  const away = email('I am out of the office.', 'other-3', { 'Auto-Submitted': 'auto-replied' });
  assert.deepEqual(await delivered(f, sent.replyTo!, away), [INBOX]);
  assert.equal((await conversation()).messages.length, 5);
  // An answer is kept without the email it answers quoted beneath, however the mail app that
  // wrote it sets a quotation off, and whole when it is nothing but one.
  const quoting = [
    'Sounds good.\r\n\r\nOn Nov 24, 2026, at 1:40 PM, DSPDispatch\r\n<contact@dispatch.test> wrote:\r\n\r\nHi Maria',
    'Sounds good.\r\n\r\n________________________________\r\nFrom: DSPDispatch <contact@dispatch.test>\r\nSent: Tuesday\r\n\r\nHi Maria',
    'Sounds good.\r\n\r\n-----Original Message-----\r\nFrom: DSPDispatch\r\n\r\nHi Maria',
    '> Hi Maria, does Thursday at 2 PM work?',
  ];
  for (const [at, text] of quoting.entries())
    assert.deepEqual(await delivered(f, sent.replyTo!, email(text, `quoting-${at}`)), [INBOX]);
  assert.deepEqual(
    (await conversation()).messages.slice(5).map((message: { body: string }) => message.body),
    ['Sounds good.', 'Sounds good.', 'Sounds good.', '> Hi Maria, does Thursday at 2 PM work?'],
  );
  // One that came with a file and says nothing is an answer too: the file is counted, not kept.
  const filed = [
    'From: Maria Alvarez <maria@northline.example>',
    'Subject: Re: Your Dispatch demo request',
    'Message-ID: <filed-1@northline.example>',
    'MIME-Version: 1.0',
    'Content-Type: multipart/mixed; boundary="part"',
    '',
    '--part',
    'Content-Type: application/pdf; name="stations.pdf"',
    'Content-Disposition: attachment; filename="stations.pdf"',
    'Content-Transfer-Encoding: base64',
    '',
    'JVBERi0xLjQK',
    '--part--',
    '',
  ].join('\r\n');
  assert.deepEqual(await delivered(f, sent.replyTo!, filed), [INBOX]);
  const withFile = (await conversation()).messages.at(-1);
  assert.deepEqual([withFile.body, withFile.attachments], ['', 1]);
  assert.deepEqual((await requests())[0].latest, { text: '', mine: false });
  // An email with no ID of its own is known by what it holds, and kept once all the same.
  const unnamed = [
    'From: Maria Alvarez <maria@northline.example>',
    'Subject: Re: Your Dispatch demo request',
    'Content-Type: text/plain; charset=utf-8',
    '',
    'No ID on this one.',
  ].join('\r\n');
  assert.deepEqual(await delivered(f, sent.replyTo!, unnamed), [INBOX]);
  assert.deepEqual(await delivered(f, sent.replyTo!, unnamed), [INBOX]);
  assert.deepEqual(
    (await conversation()).messages.slice(-2).map((message: { body: string }) => message.body),
    ['', 'No ID on this one.'],
  );
  // One that says nothing and came with nothing isn't.
  assert.deepEqual(await delivered(f, sent.replyTo!, email('   ', 'empty-1')), [INBOX]);
  // The forward is the only whole copy of an email, an answer's too: when it fails, the email
  // fails to deliver, so its sender learns of it. An answer kept by then is kept once when it
  // is sent again.
  const unforwarded = email('Kept, not forwarded.', 'forward-failed-1');
  await assert.rejects(
    delivered(f, sent.replyTo!, unforwarded, { forwardFails: true }),
    /forwarding failed/,
  );
  assert.deepEqual(await delivered(f, sent.replyTo!, unforwarded), [INBOX]);
  assert.deepEqual(
    (await conversation()).messages.slice(-2).map((message: { body: string }) => message.body),
    ['No ID on this one.', 'Kept, not forwarded.'],
  );
  await assert.rejects(
    delivered(f, REPLIES, email('Do you have a brochure?', 'other-4'), { forwardFails: true }),
    /forwarding failed/,
  );
  // Only answers' own secret signs one: an answer signed with the mail token, or offered by a
  // Worker with no secret for answers, isn't kept, and reaches whoever reads the address.
  const before = (await conversation()).messages.length;
  const signedWith = (secret: string | undefined, id: string) =>
    delivered(f, sent.replyTo!, email('Signed otherwise.', id), { REPLIES_SECRET: secret });
  assert.deepEqual(await signedWith(MAIL_TOKEN, 'mail-token-1'), [INBOX]);
  assert.deepEqual(await signedWith(undefined, 'no-secret-1'), [INBOX]);
  assert.equal((await conversation()).messages.length, before);
  // Nothing unsigned is taken as an answer.
  const unsigned = await f.request('/demo-replies', {
    token: sent.replyTo!.slice(8, 28),
    from: 'maria@northline.example',
    text: 'Hello',
    messageId: null,
    attachments: 0,
  });
  assert.deepEqual([unsigned.status, unsigned.value.error], [401, 'demo_request_unsigned']);

  // Deleted, the request's conversation is gone with every email about it the outbox held, sent
  // or waiting, its notice among them, and an answer to it finds no request.
  const count = (sql: string) => Number(db.prepare(sql).get(maria.id)!.count);
  const about =
    '(SELECT mail_id FROM demo_messages WHERE request_id=?1 UNION SELECT mail_id FROM demo_notices WHERE request_id=?1)';
  const held = () => count(`SELECT count(*) count FROM outbox WHERE id IN ${about}`);
  const mailed = held();
  // Its three replies, and its notice, all sent by now or soon to be.
  assert.equal(mailed, 4);
  // A notice still waiting, as when email is failing: far from due, to an owner there is.
  db.prepare(
    "INSERT INTO outbox(id,encrypted_message,available_at,created_at,kind,user_id) SELECT 'mail_waiting','waiting',?,?,'demo_request',id FROM users WHERE platform_owner=1 LIMIT 1",
  ).run(Date.now() + 86_400_000, Date.now());
  db.prepare("INSERT INTO demo_notices(mail_id,request_id) VALUES ('mail_waiting',?)").run(
    maria.id,
  );
  assert.equal(held(), mailed + 1);
  assert.equal((await owner.post(`/api/platform/demo-requests/${maria.id}/delete`)).status, 200);
  assert.equal((await owner.get(`/api/platform/demo-requests/${maria.id}/messages`)).status, 404);
  assert.deepEqual(
    [
      count('SELECT count(*) count FROM demo_messages WHERE request_id=?'),
      count('SELECT count(*) count FROM demo_notices WHERE request_id=?'),
      count('SELECT count(*) count FROM demo_requests WHERE id=? AND reply_token IS NOT NULL'),
      count("SELECT count(*) count FROM outbox WHERE id='mail_waiting' AND ?1=?1"),
      count("SELECT count(*) count FROM outbox WHERE kind='demo_reply' AND ?1=?1"),
    ],
    [0, 0, 0, 0, 0],
  );
  assert.deepEqual(await delivered(f, sent.replyTo!, email('Are you there?', 'answer-2')), [INBOX]);
});
