# Automations

Texts a DSP sets up once and Dispatch then sends by itself. Each automation is made from a
template, which says whom it goes to and which words its message can carry; the DSP writes the
message, picks the time and which of its connected phones sends it, and switches it on. The first template is the **Shift reminder**: every
day, at the time set, it texts everyone scheduled tomorrow.

- **Switch:** `automations`, off for every DSP until the platform owner switches it on. It
  depends on no feature: without Schedules or Dispatch Phone on, a run is skipped and says why.
- **Permissions:** `automations.view`, to see the automations and how each run went, and
  `automations.manage`, which implies it, to make, change, switch and delete them. Only
  owners hold them until a role grants them. A test is a text the member writes to a number
  they choose, so it also takes what texting from that phone by hand takes, as Dispatch Phone
  says (`may_text`): refused as `automations_test_refused` otherwise.
- **API:** `GET /api/dsp/automations` (the automations with each one's latest run, the
  templates, and the DSP's connected phones), `GET /api/dsp/automations/preview` (whom a message would go to tomorrow and how it
  reads to each), `GET /api/dsp/automations/{id}/runs` (its latest 30 runs, text by text), and,
  behind `automations.manage`, `POST /api/dsp/automations`, `/test` (the message to one number,
  from a connected phone the member may text from, written with the sample's words), `/{id}/save`
  and `/{id}/delete`.
- **Reads:** who is scheduled on a day from Schedules' `ScheduledShifts` contract, each driver's
  name, picture and phone number from the people directory, and the DSP's connected phones and how each text went from
  Dispatch Phone's `AutomatedTexts` contract, which is also what sends them. It names neither feature.
- **Data:** in each DSP's own database:
  - `automations`, each one's template, name, whether it's on, its time of day, whether backups
    get it, the phone it sends from (`phone`, Dispatch Phone's ID for it, empty until one is
    chosen), its message, and `since`, the moment it was last switched on or its time changed.
  - `automations_runs`, one per automation and day it was due: `reading`, `sent` or `skipped`
    with the reason.
  - `automations_texts`, each person a run wrote to, with the text as it read to them, or why
    they were left out (`no_number`, `refused`). Its key is the one Dispatch Phone knows the
    text by.
- **Page:** Automations, in a DSP's sidebar: the list, the templates, an automation's Setup and
  its History.
- **Audit:** every add, change, switch, delete and test, and every run sent or skipped, under
  `automations.`. A test's keeps the number it went to and the phone it went from.

## A run

A pass every minute looks at each switched-on automation of each DSP that has the feature.

- An automation is due on a day once its time has come where the DSP is (its timezone), and it
  has run at most once for that day (`UNIQUE(automation_id, day)`). A time that came before
  `since` is not owed, so switching one on at 7 PM doesn't send 6 PM's texts.
- A run that could not start within 30 minutes of its time is skipped as `missed`: a reminder
  sent hours late, after the server was down, is worse than none.
- Before anything is sent, Schedules is asked to read the schedule again, and the run waits as
  `reading` until Schedules holds a read newer than the run's start. After 15 minutes without
  one it is skipped (`schedule_not_read`): it never sends from a schedule it couldn't refresh.
  Switched off while it waits, it is skipped (`turned_off`) and writes to nobody.
- A run's texts are asked for and kept in one transaction with its end, so one cut short, as by
  a restart, is sent whole on the next pass and nobody is written to twice or left out. A run
  that can't carry on holds no other back.
- It is skipped before reading when Schedules is off (`schedules_off`), Dispatch Phone is off
  (`phone_off`) or its phone is one the DSP has connected no more (`no_phone`), or the read can't be asked for (the
  reason is Schedules' own error code, such as `connection_required`).
- It goes to drivers on a published shift tomorrow, and to backups when the automation says so,
  once each, by their earliest shift. Someone with no phone number is kept in the run as left
  out, so History shows them.
- Every text of a run goes from the automation's phone, and never from another: drivers get it
  from the number the DSP chose, and their replies go to that phone's conversations. A phone
  only offline is waited for: Dispatch Phone is given two hours to hand it each text, after
  which the text fails there, as offline or too late.
- One switched on names a connected phone (`automations_no_phone` otherwise); one off may name
  none yet, or one removed since, so it can still be changed and switched off.

## Words

A message carries words in braces, `{first_name}`, `{day}`, `{shift_start}`, `{shift_name}`,
which each person's text fills in. The editor shows them as chips; a template lists the ones it
offers. A message is at most 600 characters as written.
