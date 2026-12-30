# Contributing

`devbox run test` (or `npm run ci`) builds, tests both languages and checks formatting and lints, as CI does.
`devbox run browser` shows the interface on made-up data in a browser.

Commit messages follow [Conventional Commits](https://www.conventionalcommits.org): the next version and the release
notes come from them. **The notes are published where anyone can read them.**

## The service in MetaTrader

`mql5/Services/SignalDesk.mq5` gives the app its candles. The app contains it compiled, as `SignalDesk.ex5`, and only MetaEditor can
do that. After a change to the source:

1. Compile it: F7 in MetaEditor, with no errors and no warnings. On macOS it also works from a terminal, with the Wine that is in
   MetaTrader's app:

   ```sh
   export WINEPREFIX="$HOME/Library/Application Support/net.metaquotes.wine.metatrader5"
   repo="$PWD"
   cd "$WINEPREFIX/drive_c/Program Files/MetaTrader 5"
   "/Applications/MetaTrader 5.app/Contents/SharedSupport/wine/bin/wine" MetaEditor64.exe /portable \
     "/compile:Z:$repo/mql5/Services/SignalDesk.mq5" "/log:Z:$repo/compile.log"
   ```

2. Write the new checksum: `shasum -a 256 mql5/Services/SignalDesk.mq5 | cut -d ' ' -f 1 > mql5/Services/SignalDesk.sha256`
3. Commit the three files together. A test fails if they don't belong together.

If what the files say to each other changes, raise `VERSION` in the source and in `src-tauri/infrastructure/src/metatrader.rs`.

## Releasing

Once, before the first release:

1. Create a **public** repository, `danielfoord/signal-desk-releases`, with a README so that it has a commit. Installed
   apps download updates from it, because this repository is private.
2. Create a fine-grained GitHub token for that repository only, with read and write access to **Contents**, and save it
   here as the Actions secret `RELEASES_TOKEN`.
3. Run `devbox run update-key`, then commit `src-tauri/tauri.conf.json`. **Keep the key and its password safe, off
   this computer too.** Without them no installed app can be updated.

Then run `devbox run release`, or **Run workflow** on the Release action. If it says the password is wrong, run
`devbox run update-password`.
