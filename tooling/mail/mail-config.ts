import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import ts from 'typescript';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
interface Settings {
  environment: string;
  name: string;
  origin: string;
  sender: string;
  /** Where an owner's own messages come from and answers to them arrive, when it takes any. */
  replies?: string;
  /** Who reads what arrives at `replies` that the platform doesn't take. */
  forward?: string;
}

const address = (value: string) =>
  value.length <= 254 &&
  /^[-\w.+]+@(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,}$/i.test(value);

/** The committed configurations are examples; only this private copy names a deployment. */
export function mailConfig(settings: Settings) {
  if (!['preview', 'production'].includes(settings.environment))
    throw new Error('Environment must be preview or production');
  if (!/^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(settings.name))
    throw new Error('A valid Worker name is required');
  const origin = URL.parse(settings.origin);
  if (
    !origin ||
    origin.protocol !== 'https:' ||
    origin.origin !== settings.origin ||
    origin.username ||
    origin.password
  )
    throw new Error('A canonical HTTPS origin is required');
  if (!address(settings.sender)) throw new Error('A single sender email address is required');
  const { replies, forward } = settings;
  // Answers come back to the replies address with a token after a `+`, so it has none itself.
  if (replies !== undefined && (!address(replies) || replies.includes('+')))
    throw new Error('The replies address must be a single email address without a +');
  if (forward !== undefined && (!address(forward) || !replies))
    throw new Error('Forwarding needs a replies address and a single email address to forward to');
  const file = path.join(
    root,
    'services/cloudflare-mail',
    settings.environment === 'production' ? 'wrangler.production.jsonc' : 'wrangler.jsonc',
  );
  const template = ts.parseConfigFileTextToJson(file, fs.readFileSync(file, 'utf8'));
  if (template.error) throw new Error('Invalid mail configuration template');
  return {
    ...template.config,
    name: settings.name,
    main: path.join(root, 'services/cloudflare-mail/worker.ts'),
    send_email: [
      { name: 'EMAIL', allowed_sender_addresses: [settings.sender, ...(replies ? [replies] : [])] },
    ],
    // A Worker that takes answers signs them with a secret of their own; one without needs none.
    secrets: { required: ['MAIL_TOKEN', ...(replies ? ['REPLIES_SECRET'] : [])] },
    vars: {
      DISPATCH_ENVIRONMENT: settings.environment,
      DISPATCH_ORIGIN: settings.origin,
      MAIL_FROM: settings.sender,
      ...(replies ? { REPLIES_FROM: replies } : {}),
      ...(forward ? { REPLIES_FORWARD_TO: forward } : {}),
    },
  };
}

export function writeMailConfig(output: string, settings: Settings) {
  const config = mailConfig(settings);
  fs.mkdirSync(path.dirname(output), { recursive: true, mode: 0o700 });
  // A retry must not overwrite an existing host configuration.
  fs.writeFileSync(output, `${JSON.stringify(config, null, 2)}\n`, { flag: 'wx', mode: 0o600 });
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({
    options: Object.fromEntries(
      ['environment', 'name', 'origin', 'sender', 'replies', 'forward', 'output'].map((key) => [
        key,
        { type: 'string' },
      ]),
    ),
  });
  const read = (key: string) => {
    const value = values[key];
    if (typeof value !== 'string' || !value) throw new Error(`--${key} is required`);
    return value;
  };
  writeMailConfig(path.resolve(read('output')), {
    environment: read('environment'),
    name: read('name'),
    origin: read('origin'),
    sender: read('sender'),
    ...(typeof values.replies === 'string' ? { replies: values.replies } : {}),
    ...(typeof values.forward === 'string' ? { forward: values.forward } : {}),
  });
  process.stdout.write('Private mail configuration written. No Worker was deployed.\n');
}
