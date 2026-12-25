# Restoring a backup

How a new machine becomes the running server again, from the backups' bucket and key alone. One
DSP is put back into a running platform the same way, from step 4. What a backup holds, and what
a restore refuses, is in [the backups' README](../core/backups/README.md).

## What you need

- The backups' bucket: its account ID and name, and a token that reads and writes it.
- `BACKUPS_KEY`, from where the platform owner keeps it. Without it nothing opens.
- The settings the old server had in `config/platform.env` beyond those setup asks for (email,
  the pictures' bucket, Slack and the rest). No backup holds them.
- The newest release's archive, with its commit and version.
- Room on its disk for the backups, unpacked: the size `backups list` gives each.

## From an empty machine

1. Set the server up with `host setup production`, as its `--help` says, and install its systemd
   units, but start none. The commands below use its folder:

   ```sh
   cd ~/dispatch-platform/public
   ```

2. Add the settings to `config/platform.env`, the five `DISPATCH_PRODUCTION_BACKUPS_` ones among
   them.

3. Setup made an empty platform, which a restore won't write over. Move it aside:

   ```sh
   mkdir -m 700 made-by-setup && mv data dsps made-by-setup/
   ```

4. With the server stopped, list what the bucket holds, the newest first:

   ```sh
   systemctl --user stop dispatch-production-update.timer dispatch-production-update.service \
     dispatch-production.service
   set -a && . config/platform.env && set +a
   (cd live && services/rust/dispatch-backend backups list)
   ```

5. Restore Dispatch's own data, by the ID the list gives its backup:

   ```sh
   (cd live && services/rust/dispatch-backend backups restore <id>)
   ```

   It ends with `Restored.` and each DSP's newest backup.

6. Restore each DSP the same way, before the server starts. One that isn't back yet can't be
   opened: the DSPs page shows its setup as failed. Don't press Retry there, which makes it a new,
   empty one.

7. Start the server and its updater:

   ```sh
   systemctl --user start dispatch-production.service dispatch-production-update.timer
   ```

A refusal says what's in the way and what to do, and leaves everything as it was. To put back a
DSP whose folder is still there, move `dsps/<id>` out of `dsps` first.

## Checking it worked

- `curl -s http://127.0.0.1:5180/api/health` answers, and `systemctl --user status
dispatch-production.service` shows it running.
- Sign in as the platform owner, with the password and authenticator app from before. Everyone was
  signed out.
- Open each DSP from the DSPs page: its people, and its last collected day.
- On its Collectors page, each collector signs in again with its saved login. It may ask for a
  verification code, as this machine's browser is new to it.
- The DSP's Backups tab lists its backups, and Back up now takes another.

Then delete `made-by-setup`. The old server must never start again beside this one: both would
take and let go of backups in the same bucket. For the same reason, rehearse a restore without
starting the server, or with the `BACKUPS_` settings taken out of `config/platform.env` first.
