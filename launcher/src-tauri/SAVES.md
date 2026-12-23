# Launcher save backups

The active save tree is `<data>/7952987A/saves`. The launcher leaves the
adjacent storage, settings, and shader cache alone. Changing the data folder
changes which backups the launcher shows.

## Saving mod data during play

The **Mods** page has two local preferences. Switching or importing graphics
profiles preserves them.

- **Block incomplete mod saves** is off by default. Turn it on to reject
  a game save when a participating mod fails to prepare its data. This
  applies only when the runtime mod save services are active. With the
  switch off, the game can save even if mod data is missing.
- **Show mod save warnings** is on by default. The launcher shows a notice
  after play with a link to the logs. Blocked saves take priority over
  warnings, even when warnings are muted. A crash or launch failure takes
  priority over this notice. Details remain in the logs.

Play sets `VODKA_STRICT_MOD_SAVES` and `VODKA_MOD_SAVE_NOTIFICATIONS` to
`1` or `0` from these preferences. The runtime reports save problems on
stderr with `VODKA_MOD_SAVE_WARNING` or `VODKA_MOD_SAVE_BLOCKED`.

### Testing a separate profile on Windows

Close any running launcher before starting a validation shortcut. Its
environment can specify `VODKA_VALIDATION_DATA_DIR` and
`VODKA_VALIDATION_MODS_DIR`. Use existing absolute folders, with a dedicated
mods directory separate from the game, runtime, cache and data folders.
Play refuses an invalid override. The mods override enables native mods
for that run, so use only trusted files.

The overrides apply to Play and its command preview. The launcher keeps
its regular paths. **Saves** and **Mods** still manage the regular
installation, including backup, restore and mod file changes. Use **Play**
to run the validation session, then exit the launcher and reopen it
normally to return to the regular profile.

## Storage and recovery

A new backup lives in `<data>/7952987A/saves-backup-v1-<Unix nanoseconds>/`.
Its `saves/` directory contains the entire previous tree. Its `backup.json`
records the directory ID, reason and number of readable story slots. Older
`saves-backup-<Unix nanoseconds>/` directories contain the tree directly.
The launcher can restore both layouts.

After a successful backup, the launcher keeps the ten newest managed backups
and all backups less than 24 hours old. The count may therefore exceed ten.
Cleanup skips older-format backups and directories with missing or invalid
records. Browsing the list never triggers cleanup.

Manual backups and launcher updates copy into a temporary directory on the
save volume. Updates take a snapshot after package verification, before
installing files. A backup error stops installation. An absent active tree
requires no backup.

Import and restore stage and validate the replacement before moving the
active directory into its backup. The launcher then renames the complete
staged tree into place. If that rename fails, the launcher moves the backup
back. If the rollback also fails, the error identifies the retained copy.
Each rename is atomic. A power loss between renames can leave the active
path absent. In that case, open Saves and restore the latest intact backup
before playing.

## UI integration

Use the typed functions in `launcher/src/api/saves.ts`. Dates are Unix
seconds. Treat labels, paths and reasons as plain text. Pass the preview
unchanged to `importSaves` after confirmation. It compares the current and
staged inventories again before swapping. Slot identity includes the profile,
title and container name, across both legacy and versioned formats. The
import retains other live story slots and takes non-story data from the
source. Restore replaces the entire tree. Keep the returned backup ID for
undo. A null ID means there was no previous tree.

The pre-redesign `import_saves` command still replaces the entire tree and
returns a message for existing callers. Use `import_save_slots` for the
Saves page and first-run import.
