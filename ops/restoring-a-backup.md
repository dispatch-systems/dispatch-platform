# Restoring a backup

How a new machine becomes the running server again, its data from the backups' bucket and key
alone. One DSP is put back into a running platform the same way, from step 4. What a backup holds,
and what a restore refuses, is in [the backups' README](../core/backups/README.md).

## What you need

From the backups:

- The backups' bucket: its account ID and name, and a token that reads and writes it.
- `BACKUPS_KEY`, from where the platform owner keeps it. Without it nothing opens.

What no backup holds:

- The settings the old server had in `config/platform.env` beyond those setup asks for (email,
  the pictures' bucket, Slack and the rest). The nightly backups of DSPs leave their pictures out:
  those are in the pictures' bucket, so its settings have to be there before the server starts.
- The map's public house numbers, which anyone can build again: install the file as
  [Live Routes' README](../features/live_route_data/README.md) says.
- The tunnel the site is reached through: `cloudflared` in `~/.local/bin`, its
  `config/cloudflared.yml`, and the credentials file that names. Without the old one's, make a new
  tunnel and point the site's addresses at it.

For the machine:

- The newest release's archive, with its commit and version, and a clone of the repository at that
  release, for its systemd units and the browser's installer.
- Room on its disk for the backups, unpacked: the size `backups list` gives each.

## From an empty machine

1. In the clone, install the browser the collectors use:

   ```sh
   sudo python3 ops/launchers/install-browseros.py
   ```

2. Set the server up with `host setup production`, as its `--help` says. Copy the
   `dispatch-production` units from the clone's `ops/systemd` to `~/.config/systemd/user`, but
   start none. The commands below use the server's folder:

   ```sh
   systemctl --user daemon-reload
   cd ~/dispatch-platform/public
   ```

3. Add the settings to `config/platform.env`, the five `DISPATCH_PRODUCTION_BACKUPS_` ones among
   them, and put `cloudflared.yml` in `config`. Setup made an empty platform, which a restore won't
   write over. Move it aside:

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

   It ends with `Restored.` and each DSP's newest backup, those added since this one was taken
   among them.

6. Restore each DSP the same way, before the server starts. One that isn't back yet can't be
   opened: the DSPs page shows it as Disabled, with Retry in its menu. Don't press Retry, which
   makes it a new, empty one.

7. Start the server, its updater and its tunnel, now and whenever the machine starts:

   ```sh
   sudo loginctl enable-linger "$USER"
   systemctl --user enable --now dispatch-production.service dispatch-production-update.timer \
     dispatch-production-tunnel.service
   ```

A refusal says what's in the way and what to do, and leaves everything as it was. If the bucket
doesn't answer part way, or the machine stops, run the same command again.

To put back a DSP whose folder is still there, move `dsps/<id>` out of `dsps` first, and keep it.
Pictures that came since the backup stay in the pictures' bucket for 30 days, though the restored
DSP doesn't show them: until then, the folder moved aside can still take its place back whole.

## Checking it worked

- `curl -s http://127.0.0.1:5180/api/health` answers, and
  `systemctl --user status dispatch-production.service dispatch-production-tunnel.service` shows
  both running.
- Sign in at the site as the platform owner, with the password and authenticator app from before.
  Everyone was signed out.
- Open each DSP from the DSPs page: its people, and its last collected day.
- On its Collectors page, each collector signs in again with its saved login. It may ask for a
  verification code, as this machine's browser is new to it.
- The DSP's Backups tab lists its backups, and Back up now takes another.

Then delete `made-by-setup`. The old server must never start again beside this one: both would
take and let go of backups and pictures in the same buckets.

## Rehearsing

Rehearse a restore up to step 6, and never start the server: with the live one's settings and the
DSPs' saved logins, it would let go of the live server's backups and pictures in their buckets,
send its email and Slack messages, and sign in to its DSPs' accounts.
