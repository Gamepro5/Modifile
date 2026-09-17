# Modifile

One mod manager for all your games.

Modding a few different games usually means installing a few different mod managers, and some of them have ads, want an account, or keep running in the background. Modifile is one small app that does all of it.

**Games:** Minecraft, World of Warcraft, Valheim, R.E.P.O., Team Fortress 2, The Sims 4, Cyberpunk 2077, and Guilty Gear -Strive-. You can also [add your own](#adding-a-game).

**Mods from:** Modrinth, CurseForge, Thunderstore, Nexus Mods, GameBanana, GitHub, GitLab, and Gitea.

## Download

Get it from the [releases page](https://github.com/Gamepro5/modifile/releases). On Windows, run the setup exe. On Linux, run the AppImage. It can update itself after that.

## How to use it

1. Pick a game and make a profile, or import one from CurseForge, r2modman, Thunderstore, Prism, or the Modrinth App.
2. Search for mods and add them.
3. Press **Activate** to put them in your game folder. They stay there until you press **Deactivate**, so you can close Modifile and launch the game however you want.

For Minecraft, Valheim, and R.E.P.O., you can just press **Play**. It gives the profile its own folder, so your mods never go in your game folder (Valheim and R.E.P.O. do need a few small loader files there).

To send a profile to a friend, export it and give them the `.mfpack` file.

## Good to know

- CurseForge needs your own API key (it's free), and Nexus needs a free account. The app shows you where to get them.
- Compiled mods with no public source code are blocked by default. This is most Thunderstore mods, so you will probably have to allow them in Settings.
- Modifile can't tell if a mod will get you banned. Be careful with online games like TF2.
- It never deletes a file it didn't put there.

## Adding a game

Each game is a small `.toml` file that says where its mods go. Copy one from [`packs`](packs), edit it, and load it from the home page.

## Command line

There is also a command line version. See `modifile --help`.

```sh
modifile new main --game wow --target retail
modifile add main WeakAuras/WeakAuras2
modifile update main
modifile activate main
```

## Building

You need Rust and Node.js 18+. Run `.\build_all.ps1 -WindowsOnly` on Windows or `./build_all.sh --bootstrap` on Debian/Ubuntu (it installs the libraries it needs).

## License

[PolyForm Noncommercial 1.0.0](LICENSE). Free for anything noncommercial. Ask me first if you want to make money with it.
