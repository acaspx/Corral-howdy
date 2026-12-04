# Privacy and removing Corral

- **No account and no telemetry.** Corral talks only to the providers you connect, any MCP servers you add, and GitHub when it checks for updates. If GitHub can't be reached, it checks studioacas.com instead.
- **Keys** are kept in your Mac's Keychain, and read only when a request is sent.
- **History,** meaning tasks, traces and spend, stays in a database on your Mac, in `~/Library/Application Support/com.studioacas.corral`.
- **Linked apps** such as Muse and your dot are never driven or read by Corral. You set their status yourself.

## Removing Corral

With Homebrew:

```
brew uninstall --zap --cask corral
```

`--zap` also deletes Corral's settings, history and caches. Without Homebrew, drag Corral to the Trash, then delete the folder above.

Your keys stay in the Keychain until you remove them. Open Keychain Access, search for "corral", and delete the entries. Then revoke the keys on each provider's site too.
