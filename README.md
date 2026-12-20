# Modifile

One mod manager for all your games.

## Why Modifile

Modding a handful of games usually means a handful of mod managers: the
CurseForge app for Minecraft and World of Warcraft, r2modman or Thunderstore Mod
Manager for Valheim and R.E.P.O., Prism for Minecraft again, and a pile of
manual downloads for everything on GameBanana. Each is another app to install,
update and learn, and several come with ads, accounts and launchers that keep
running in the background.

Modifile replaces all of them with one small app:

- **Every game in one place.** Minecraft, World of Warcraft, Valheim, R.E.P.O.,
  Team Fortress 2, Cyberpunk 2077, Guilty Gear -Strive-, and any other game
  someone writes a short pack file for, with mods from Modrinth, CurseForge,
  Thunderstore, Nexus Mods, GameBanana, GitHub and more.
- **Light on your disk.** Each download is stored once and shared by every
  profile that uses it. Ten profiles of one modpack take the space of one,
  switching profiles copies nothing, and a profile itself is a small text file.
- **No ads, no account, no bloat.** Nothing to sign in to, nothing tracking
  you, nothing running while you play. Everything happens on your own
  computer; the only traffic is downloading the mods you asked for and, if you
  leave it on, checking for a newer Modifile.
- **Your old setup comes with you.** Profiles from CurseForge, r2modman,
  Thunderstore Mod Manager, Prism and the Modrinth App come over with the same
  mods at the same versions (see
  [Coming from another mod manager](#coming-from-another-mod-manager)).

It files your mods into place and then gets out of the way.

Two binaries, no runtime dependencies:

| | size |
|---|---|
| `modifile` (CLI) | 6.6 MB |
| `modifile-gui` (desktop) | 12.0 MB |

## Four rules it is built around

1. **Nothing runs while you play.** Mods are hard-linked into the game
   directory and stay there. Launch from Steam, a shortcut, or anywhere else.
   There *is* a Play button, and it does not break this: it gives the profile a
   directory of its own and points the game at it for that run, so nothing has
   to watch the session and nothing has to be undone afterwards. See
   [Play](#play).
2. **Profiles do not duplicate the game.** One content-addressed store, hard
   links into the game directory. A profile costs a text file. Switching
   profiles moves zero bytes.
3. **Game support is data, not code.** A game pack is a TOML file. It can
   express paths and globs and nothing else. It cannot execute anything, which
   matters when packs come from strangers.
4. **Honest about what it installs.** A trust ladder that refuses to pretend a
   compiled binary is readable source, and holds back compiled mods with no
   public source unless you allow them.

## Download

Prebuilt releases for Windows and Linux are on the
[releases page](https://github.com/Gamepro5/modifile/releases):

| file | for |
|---|---|
| `…-x86_64-windows-setup.exe` | Windows: installs Modifile for your user (no admin prompt), adds it to the Start menu and Windows search, puts `modifile` on your PATH, and registers it under **Settings → Apps** so it can be uninstalled like anything else |
| `…-x86_64-windows.zip` | Windows, portable: unpack anywhere and run |
| `…-x86_64-linux.tar.gz` | Linux: unpack, run, then **Settings → Install** (or `./modifile install-app`) to install it properly |

The archives hold both binaries and depend on nothing else. The Linux build is
made on Ubuntu 22.04, so glibc 2.35 or newer is enough. Verify a download
against `SHA256SUMS.txt` if you like.

Installed or unzipped, Modifile updates itself the same way (see
[Modifile updates itself](#modifile-updates-itself)). Uninstalling removes the program, its
shortcuts and its PATH entry, and nothing else: your profiles, downloads and
settings in `%APPDATA%\modifile` stay, as do mods already deployed into games.

**Installing on Linux** is the same idea as the Windows setup program, done the
freedesktop way and only for your user: no root, nothing outside your home
folder. Run the app from wherever you unpacked it and press **Settings →
Install → Install as an app**, or run `./modifile install-app` from that folder.
That puts the programs in `~/.local/lib/modifile`, links
`~/.local/bin/modifile` so the command works in any terminal, and adds Modifile
to your app launcher with its icon. Updates install there from then on, and the
folder you unpacked can be deleted. `modifile uninstall-app` takes exactly
those files back out; profiles, downloads and settings stay.

Or build it yourself; see [Building](#building).

Mods come from GitHub, GitLab, Gitea/Forgejo, Modrinth, Thunderstore and
CurseForge, and **modpacks** from Modrinth, Thunderstore and CurseForge, so one
tool covers a Minecraft `.mrpack` and a R.E.P.O. Thunderstore pack without
keeping two launchers around.

## The new app (Tauri)

`crates/modifile-app` is the replacement for `modifile-gui`: the same core,
with the window drawn as a web page in the **system** webview (WebView2 on
Windows, WebKitGTK on Linux) instead of egui. No bundled browser, so it stays a
small native binary rather than a 150 MB Electron app. It is laid out for wide
screens instead of one long column:

- **A profile is a workspace.** Its header carries the game version and loader
  (click to change them, with a per-mod compatibility check first), the modpack
  it came from (and whether that pack has a newer version), and Play / Start
  server / Download. Tabs below: **Mods**, **Add mods**, **Installs**,
  **Settings files**, **Activity**.
- **Mods** is a dense table (icon, name, version, side, status) with filters
  (from the pack, added by you, libraries, disabled, held back, needs attention),
  bulk actions, and an inspector for the selected mod: its builds for your
  version, which side it installs on, what needs it, where its source is.
- **Add mods** searches only builds for the profile's version and loader, with
  the result list and the mod's page side by side. Adding a mod adds the
  libraries it requires.
- **Installs** is where the client's own folder, the loader, and a dedicated
  server live.

Build and run it:

```sh
cd crates/modifile-app/ui
npm install                        # from inside the folder: on Windows,
npm run build                      # `npm --prefix <dir> install` ignores the prefix
cd ../../..
cargo run -p modifile-app
```

For live reloading while editing the UI, run
`cargo tauri dev -- --no-default-features` inside `crates/modifile-app`: the
default build serves the bundled `ui/dist`, the dev one a Vite server.

It is outside the workspace's `default-members` until it replaces
`modifile-gui`, so `cargo build` and the release workflow are unchanged.

## Minecraft: own folders, servers, versions

**Every Minecraft profile has a folder of its own.** It is installed and stays
installed; the Minecraft launcher gets a `<profile> (Modifile)` entry pointing
its game directory there, with the profile's loader build selected, so it
works however you start the game. `.minecraft` stays vanilla and profiles never
swap each other out. A profile can still be switched to the old behaviour
(swapped into `.minecraft` on Activate) under **Installs**, or with
`modifile set <profile> --install shared`.

**Servers are built, not found.** Give a profile a folder and Modifile puts a
dedicated server there:

- the server jar, checked against Mojang's published SHA-1;
- the loader: Fabric's server launcher, or **Forge / NeoForge by running their
  official installer** (`--installServer`), downloaded from their own Maven;
- `start.bat` and `start.sh`, with the memory you chose, which work without
  Modifile;
- `eula.txt`, only when you say you accept the EULA;
- the profile's mods, minus the client-only ones.

The folder then stays in step with the profile (every download updates it)
and is never swapped. **Start server** opens it in a console window of its own,
so closing Modifile does not stop it. Worlds and `server.properties` are never
touched, and deleting the profile leaves the folder.

```sh
modifile server java  pack                      # which Java it needs, which you have
modifile server setup pack --dir ~/servers/pack --memory 6144 --accept-eula
modifile server start pack
```

**Java is found, not demanded.** Each Minecraft version says which Java it was
built for. Modifile looks on `PATH`, `JAVA_HOME`, the usual vendor folders, and
inside the Minecraft launcher's own runtimes (which everybody who plays already
has), and picks the exact major, or the nearest newer one.

**Versions are chosen from what exists.** The game version comes from Mojang's
list and the loader build from Fabric's, Quilt's, Forge's or NeoForge's own,
instead of a text box. Mods are resolved only against builds for that version
and loader, on CurseForge too, which used to accept a Fabric build into a Forge
profile. Changing either first shows, mod by mod, which have a build for the
new combination; the ones that do not are switched off, not removed.

```sh
modifile mc versions
modifile mc loaders neoforge 1.21.1
modifile compat pack --game-version 1.21.1            # what would follow
modifile compat pack --game-version 1.21.1 --apply
```

**Dependencies and sides.** Adding a mod adds the libraries it declares as
required (Fabric API for most Fabric mods), marked as such, and keeps a mod its
source calls client-only (shaders, Sodium, minimaps) off the server.

**Memory.** The launcher's default 2 GB is too little for a big pack, so each
profile gets a suggestion that grows with its mod count (4 GB past 40 mods,
6 GB past 120, 8 GB past 250), never more than half the computer's RAM. Change
it under **Installs → Starting the game**; the launcher entry is rewritten
straight away. A `.mfpack` carries its author's choice as a recommendation.

**Launch options are generic, and only yours.** A game pack declares that its
game takes a memory size (`[launch.memory]`, with `default_mb`, `min_mb` and
`scale_with_mods`), and a `.mfpack` may carry `memory_mb`. Neither can carry
arguments: Java arguments alone can run programs (`-XX:OnOutOfMemoryError`,
`-javaagent`), and a pack must never name something to execute. Extra
arguments are a setting you type, per profile: Java arguments for Minecraft,
game arguments for anything Play starts.

## Modpacks remember where they came from

A profile made from a modpack records the pack and its version, which mods the
pack chose and which you added, and which pack mods you took out. **Updating
the pack** reads the new version and shows the difference first: the pack's own
mods follow the pack, yours stay, and the ones you removed stay removed. The
pack's loader build is held, as its mods are.

```sh
modifile pack update pack            # show what the newest version changes
modifile pack update pack --yes      # take it
modifile pack update pack --from ./Newer.Pack.mrpack --yes
```

## Quick start (GUI)

Run `modifile-gui`. Everything is doable from the window; you never need the
terminal.

The first start opens a short walkthrough. Its second step is the one-time
chore worth doing straight away: a **CurseForge API key**, without which
CurseForge mods and modpacks don't download at all, and a **GitHub token**,
without which a large pack can run into GitHub's 60-checks-an-hour limit. You
can paste both right there. **Settings → Hints → Reset hints** shows the
walkthrough again.

The side bar holds your games: at first, the ones found on this PC or with
profiles. Right-click one to unpin it; the home page (the **+** at the bottom of
the side bar) lists **all supported games** with a search and a pin on each,
and **Add a game from a .toml…** adds a game from a pack file someone wrote
(see [Writing a game pack](#writing-a-game-pack)). A game you added can be
removed again from its page; the ones Modifile ships are only ever unpinned.

### Coming from another mod manager

**From another app…** (home page, or **Import…** on a game's page), or `modifile migrate`,
turns another manager's profile into a Modifile one. It finds them in their
usual places, or reads any folder you point at:

| App | What it reads |
| --- | --- |
| CurseForge (Minecraft) | `minecraftinstance.json`: game version, loader, the exact CurseForge file of every mod |
| CurseForge (World of Warcraft and other games) | `agent/GameInstances/AddonGameInstance.json`: each game folder it manages, with the exact file of every addon, on or off. Point at the game folder (`…\_retail_`) or pick it from the list |
| r2modman, Thunderstore Mod Manager | `mods.yml`: Thunderstore packages at exact versions, on or off, plus `BepInEx/config` |
| Prism Launcher, MultiMC | `mmc-pack.json` for the version and loader; `mods/.index` for the exact CurseForge file of each mod, even ones Prism failed to download; then the remaining jars. An instance made from a CurseForge modpack stays that pack, so it can be updated as one |
| Modrinth App, any folder of jars | each jar looked up on Modrinth by checksum, which also tells the version and loader |
| Gale, any BepInEx folder | the `manifest.json` each Thunderstore package leaves in its plugin folder |

Mods keep their exact versions and whether they were switched on. Jars no
index knows become mods from your own files, one each. Settings come along
(`config/`, `defaultconfigs/`, `kubejs/`, `scripts/`, `options.txt`, resource
and shader packs, and whatever else a modpack put there); worlds stay where
they are. The other app's files are only read.

WoW addons brought over from CurseForge are still in the game folder
afterwards. Activating the new profile there finds them identical to what it
would install and takes them over, rather than copying anything; addons
CurseForge didn't manage get the usual
[adopt / move out / leave](#mods-that-were-already-there) question.

1. Pick your game from the rail down the left, or the **Choose a game** grid.
2. **＋ New profile**, or **Import…** to start from someone else's: pick where
   it comes from (a store, an r2modman code, a file, a `.mfpack`, another app).
3. **Browse mods** to search, or paste a link. **Check mod versions** downloads
   them; **Activate** puts them in the game.
4. Launch the game however you normally do, or press **▶ Play**, which gives
   the profile its own folder and leaves your install untouched.

**Modifile is still not a launcher**, in the sense that matters: nothing has to
be running for your mods to work, and nothing watches your session. Play hands
the game a directory and gets out of the way. See [Play](#play).

The window is arranged the way a storefront client is, because that part of
CurseForge is genuinely good: a rail of games, a page per game, tabs for
profiles and browsing. What is missing is the rest of it: no ads, no account,
no background service, no duplicated game installs. Mod icons, screenshots and
game art are fetched from the same indexes the mods come from and cached on
disk; **Settings → Artwork** turns the lot off and frees the textures, and
everything still works without a single picture.

**Deactivate** takes a profile's mods back out so the game runs
vanilla again; nothing is lost, your settings are saved into the profile and you
can activate it again whenever.

If your game folder wasn't found automatically, press **Choose folder…** in the
**Game folders** card on that game's page. The choice is remembered for every
profile of that game. **Settings** holds the GitHub token, the artwork and
update switches, and the download cleanup, and **Settings → Games & folders**
shows every game's detected paths at once.

## Quick start (CLI)

```sh
modifile init                             # write the bundled packs
modifile games                            # what was found on this machine
modifile new wow-main --game wow --target retail
modifile add wow-main WeakAuras/WeakAuras2
modifile update wow-main                  # check GitHub, download
modifile activate wow-main                # put the mods in the game
modifile deactivate wow retail            # take them out again — vanilla
```

**Profile names are per game.** Every game can have its own `main`; the name
only has to be unique within the game it belongs to. Commands take a bare name
while it is unambiguous, and ask you to qualify it when it is not:

```sh
modifile show main            # fine, until two games have one
modifile show valheim/main    # always unambiguous
```

Profiles that already existed are moved into their game's directory
automatically on first run, with their versions and saved settings.

**Updates are per profile.** `modifile update <profile>` touches that profile
and nothing else; in the GUI, *Check mod versions* does the profile on screen. After the
profile moves to another game version or loader, it also offers each mod's
build for the new one, even when that build is older than what you have.
Updating everything is a separate, explicit thing (`modifile update --all`, or
*Check every game for updates* on the all-games page), because it downloads a
lot and changes profiles you were not looking at.

A mod can be restricted to one side of the game, which matters for a dedicated
server:

```sh
modifile add vh-server Grantapher/ValheimPlus --target server
```

In the GUI each mod row has a **client + server / client only / server only**
control, shown for games that actually have a dedicated server.

Then launch the game however you normally do.

`modifile auth` saves a GitHub token. Without one you get GitHub's 60 requests/hour,
and an unauthenticated `304 Not Modified` still spends one of them. With a
token you get 5000/hour and revalidations become free.

### The rest of the commands

| command | what it does |
|---|---|
| `modifile show <profile>` | mods, versions, trust, active state |
| `modifile rename <old> <new>` | rename a profile, keeping mods, downloads and settings |
| `modifile delete <profile> --yes` | delete a profile; downloads and other profiles untouched |
| `modifile versions <profile> <mod>` | every release of a mod, and which this game can install |
| `modifile hold <profile> <mod> <version>` | run a specific version instead of the newest |
| `modifile hold <profile> <mod> --latest` | follow the newest release again |
| `modifile export <profile>` | write a shareable `.modifile.json` |
| `modifile import <file>` | create a profile from one someone sent you |
| `modifile update <profile>` | check that profile's mods and download what is missing |
| `modifile update --all` | every profile of every game, deliberately |
| `modifile pack search <query> --game <id>` | find a modpack |
| `modifile pack info <file\|link\|id>` | what a modpack contains, importing nothing |
| `modifile pack add <file\|link\|id>` | turn a modpack into a profile |
| `modifile play <profile>` | start the game with this profile's own folder |
| `modifile play <profile> --set-command <cmd>` | how to start this game, for one no pack can name |
| `modifile selfupdate --check` | is there a newer Modifile? |
| `modifile selfupdate --yes` | install it |
| `modifile trust` | what Modifile is currently willing to install |
| `modifile trust --allow-no-source true` | accept mods nobody can audit |
| `modifile root <profile> <target> <path>` | point a target at a directory autodetection missed |
| `modifile verify <profile>` | check the deployment is intact; finds files a game patch clobbered |
| `modifile repair <profile>` | checksum the stored copies and put changed or missing files back |
| `modifile undeploy <game> <target>` | remove everything, leaving a clean game directory |
| `modifile storage` | what is downloaded and which profiles still want it |
| `modifile storage --clean` | delete downloads nothing references |
| `modifile config show <profile>` | the config files this profile keeps |
| `modifile config reset <profile> --yes` | back to the mods' shipped defaults |
| `modifile config import <profile> --from <other>` | copy another profile's settings |
| `modifile config import <profile> --from-game` | adopt settings already in the game folder |

## Building

```sh
cargo build --release -p modifile-cli   # CLI only, no GUI dependencies
```

The desktop app (`crates/modifile-app`, Tauri) needs Node.js 18+ for its front
end, which is compiled into the binary, so build that first:

```sh
cd crates/modifile-app/ui && npm ci && npm run build && cd ../../..
cargo build --release -p modifile-app
```

`build_all.ps1` (Windows) and `build_all.sh` (Linux) do all of this and package
it the way releases are packaged. The old egui window (`crates/modifile-gui`)
still builds with a plain `cargo build`, but no release ships it any more.

### Linux

On Linux the app is built as an **AppImage**: one executable file that carries
WebKitGTK and GTK inside it, published as `modifile-gui`. Users need none of
those libraries installed. A bare Tauri binary would need the system's
WebKitGTK 4.1, which many systems (SteamOS among them) lack, and a missing
library stops a program before it can say why.

Building it needs the headers, a C toolchain for `aws-lc-sys`, and Node.js 18+:

```sh
# Debian / Ubuntu
sudo apt install build-essential cmake pkg-config file \
     libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev \
     libjavascriptcoregtk-4.1-dev librsvg2-dev libxdo-dev libssl-dev

# Fedora
sudo dnf install gcc gcc-c++ cmake pkgconf-pkg-config file \
     webkit2gtk4.1-devel gtk3-devel libsoup3-devel \
     javascriptcoregtk4.1-devel librsvg2-devel libxdo-devel openssl-devel

./build_all.sh                  # or --bootstrap to install the apt list above
```

CI (`.github/workflows/ci.yml`) builds the AppImage on every push and starts it
under a virtual display; the release does the same before publishing, so an
AppImage that would not open never reaches anyone.

Running an AppImage uses FUSE, which desktop distributions and SteamOS
provide. Without it, `./modifile-gui --appimage-extract-and-run` works too.

On a headless server, build with `-p modifile-cli` and skip all of the above.

### Release archives

`build_all.sh` (Linux) and `build_all.ps1` (Windows) build both binaries and
package them the way the releases are packaged, into `dist/`:

```sh
./build_all.sh --bootstrap      # installs the toolchain and headers, once
./build_all.sh                  # dist/modifile-vX.Y.Z-x86_64-linux.tar.gz
```

```powershell
.\build_all.ps1                 # Windows natively, Linux through WSL
.\build_all.ps1 -WindowsOnly    # just the zip
```

There is nothing to cross-compile with: the Linux build needs a C toolchain for
`aws-lc-sys` and the windowing headers for the GUI, so `build_all.ps1` hands
that half to WSL rather than pretending. For an actual release, push a tag and
let the runners do it. They build each platform on its own machine, and Linux
on an older distro than yours:

```sh
git tag v1.0
git push origin v1.0            # .github/workflows/release.yml
```

That builds both platforms and attaches the archives and `SHA256SUMS.txt` to a
draft release, leaving the notes for you to edit before publishing. Publishing
a release from the GitHub web UI works too; the archives are uploaded into it
when the build finishes. Either way the tag may be written `v1.0` or `1.0`, but
it has to start with a digit or a `v`.

## Supported games

Bundled packs: **World of Warcraft** (retail, Classic Era, progression Classic,
Forever),
**Valheim** (client + dedicated server), **Minecraft** (client + dedicated
server), **R.E.P.O.**, **Team Fortress 2**, **The Sims 4**, **Cyberpunk 2077**,
**Guilty Gear -Strive-**. Adding a game means writing a TOML file, not
recompiling.

### The Sims 4

The Sims 4 reads mods from `Documents\Electronic Arts\The Sims 4\Mods`, not from
where the game is installed, so that user folder is the one Modifile manages,
for the EA app and Steam alike. It is found through Windows' own record of
where Documents is, so a Documents folder moved to OneDrive or another drive is
found too. Every profile shares the one Mods folder: Activate and Deactivate
swap them, as with World of Warcraft. Saves, Tray (the library) and
`localthumbcache.package` are never touched, and nothing installs into them.

The game ignores a script mod (`.ts4script`) more than one folder deep inside
Mods, and a `.package` more than five deep, without any message. The pack's
install rules keep every file within those limits, whatever shape the archive
is.

Modifile never changes the game's settings. Mods stay switched off until you
tick **Enable Custom Content and Mods** and **Script Mods Allowed** under Game
Options → Other and restart the game, and the game switches them off again
after some patches. Mods come from CurseForge, which needs your own CurseForge
key (Settings → Sources). A script mod is compiled Python that runs with no
sandbox, so one that publishes no source code is refused unless you allow
that in Settings.

### Online games and anti-cheat

Team Fortress 2 is played on Valve's servers under VAC, its anti-cheat. Some
mods are allowed there (HUDs, hitsounds, most cosmetic skins) and some can get
an account banned for good, and Modifile has no way to tell which: it installs
files, it does not judge them. So the game's page carries a warning, the first
activation asks you to confirm you understand, and `modifile activate` repeats
it. Any pack for an online game whose servers the publisher runs can do the
same with an `[online]` section (see below).

Dedicated servers are first-class. A Valheim profile deploys to the client and
the server from one mod list; a Minecraft profile sends `.jar` files to both
sides but keeps shaderpacks off the server, because a server has no renderer.

## Writing a game pack

A pack is a `.toml` file in the packs directory. This is the whole schema.

```toml
schema = 1

[game]
id = "valheim"
name = "Valheim"

# Logical path names, relative to a target's root directory.
[paths]
plugins = "BepInEx/plugins"
config  = "BepInEx/config"

# Directories the *profile* owns rather than the mods. Captured when you switch
# away, restored when you switch back, so two profiles keep two different
# configs. Never hard-linked — see "Config files" below.
[state]
paths = ["config"]

# Which file to take out of a release that may carry a dozen.
[assets]
prefer = ["*-{flavor}.zip"]   # {flavor} comes from the target
accept = ["*.zip", "*.dll"]
reject = ["*sources*", "*.pdb"]
unpack = ["*.zip"]            # everything else installs as a single file

# Where each file in the archive lands. First match wins.
[[install]]
match   = "**/plugins/**"     # glob over the archive-relative path
into    = "plugins"           # a name from [paths]
strip   = "plugins/"          # drop this prefix
flatten = false               # or discard directory structure entirely
targets = ["client"]          # omit for all targets
mutable = false               # true = a default the user will edit: copied,
                              # only if absent, and never removed
skip    = false               # true = matched and deliberately not installed
strip_components = 0          # drop this many leading folders first
wrap    = false               # true = put it in a folder named after the
                              # download (TF2's custom/<name>/), for archives
                              # that ship that folder's contents loose

# Files inside a mod folder that are the game's own, never offered for
# adopting or moving out. Globs from the game folder; a top-level key, so it
# goes above the first [section].
game_owned = ["tf/custom/readme.txt", "tf/custom/workshop/**"]

# For an online game whose servers the publisher polices: shown on the game's
# page and confirmed once before mods first go in.
[online]
anti_cheat = "VAC"
note = "What is known to be allowed, and what is not."

# A target may also name how to start the game. Paths inside the game folder
# only — a pack can never name a command. See "Play".
launch = ["Wow.exe", "World of Warcraft.app"]

# How this game can be pointed at a profile's own folder. Omit it and the game
# gets no Play button, which is the right answer for one that cannot be
# redirected. See "Play".
[instance]
kind = "doorstop"                                # or "minecraft-launcher"
target = "BepInEx/core/BepInEx.Preloader.dll"    # what doorstop invokes
# The only things an instanced profile writes into the real game folder,
# because the game loads them by name at startup. Inert unless Modifile
# launches the game with redirection switched on.
game_files = ["winhttp.dll", "doorstop_config.ini"]
# Give each profile's client a folder of its own by default, rather than
# swapping it into the game's folder. Only meaningful where the game can be
# pointed there permanently (Minecraft's launcher); see "Minecraft" above.
own_by_default = false

# Games whose mods are built per game version and loader.
[versions]
loaders = ["fabric", "forge"]
needs_game_version = true
catalog = "minecraft"        # a version list Modifile knows how to fetch

# A target is a client, a dedicated server, or a game flavor.
[[targets]]
id      = "server"
name    = "Valheim Dedicated Server"
kind    = "server"            # client | server
markers = ["valheim_server.exe", "valheim_server.x86_64"]  # any one identifies it
processes = ["valheim_server.exe"]   # deploying is refused while these run
candidates = ["${HOME}/.steam/steam/steamapps/common/Valheim dedicated server"]
asset_reject = ["*-client*"]  # rejections only this target applies
standalone = false            # true = Modifile builds it in a folder you choose
                              # (a Minecraft server) instead of finding it

[targets.steam]
app_id = 896660
dir    = "Valheim dedicated server"   # under steamapps/common
```

Steam libraries are discovered by parsing `libraryfolders.vdf`, so a game on a
second drive is found without configuration.

In `candidates`, `${VAR}` is an environment variable, and a guess naming one
that is not set is skipped. `${DOCUMENTS}` is the exception: it is the user's
Documents folder as the OS records it, which follows a move to OneDrive or
another drive where `${USERPROFILE}/Documents` would not.

`unpack` is declared rather than sniffed on purpose: a Minecraft `.jar` is a zip
that must be installed **unopened**, and file magic cannot tell you that. What
gets unpacked can be a `.zip`, `.7z` or `.rar`; the format is told from the
file's first bytes, since a GameBanana `.zip` is sometimes a RAR inside.

In globs, `*` matches across folders too: `*.res` matches `hud/resource/a.res`
as well as `a.res`. To act only on files at the top of an archive, put a
`*/**` rule above it, which claims everything inside a folder first.

`skip` exists because matching is first-wins and the general rules carry no
target restriction. A modpack's `client-overrides/config/**` has to be claimed
for the server by *something*, or it falls through to the plain config rule and
gets planted on a dedicated server, which is the one thing naming the tree
"client" was meant to prevent. The same rule keeps Thunderstore's `manifest.json`
and `icon.png` out of a game directory.

In `[search]`, `thunderstore_community` is the slug in the site's own URL:
`thunderstore.io/c/repo/` is `"repo"`. It is what lets a downloaded Thunderstore
pack be matched to a game, because a Thunderstore package records no game
anywhere. `curseforge_class_id` and `curseforge_modpack_class_id` are per-game
numbers, not universal ones. `gamebanana_game_id` is the number in the game's
GameBanana address: `gamebanana.com/games/297` is Team Fortress 2.

## Downloads are not an archive

Updating a mod does not keep the old version around. The superseded download is
removed as part of the update, because nothing references it and re-downloading
is one request.

A download is *not* waste just because its profile is switched off (that is
what profiles are for), so those are kept and labelled as such:

```
3 download(s), 1.4 MB total

    1.4 MB  ValheimPlus 0.10.1.2               kept for switched-off profiles
            in `main`
   31.5 KB  unused (0ed9d9ec1820)              UNUSED
```

`modifile storage` shows the list; **Settings → Downloads** in the GUI shows the
same thing with a Delete button per unused item. A download is only ever called
unused when *no* profile's lockfile mentions it.

## Sharing a profile

```sh
modifile export raiding --note "Valheim co-op, tuned configs"
# -> raiding.modifile.json
```

One JSON file you can drop in Discord. It holds the mod list, the exact versions
you are running, and your config files. Your friend runs `modifile import
raiding.modifile.json` (or **Import a shared profile…** in the GUI) and gets a
profile pinned to your versions, with your settings already in place.

What a bundle deliberately does *not* contain is the mods themselves, or hashes
presented as trustworthy. Their copy resolves every mod from GitHub on their own
machine, verifies each download against GitHub's published digest, and runs the
trust ladder locally. A bundle from a stranger can waste your time; it cannot
hand you a binary nobody else can see.

**A newer pack updates the profile you already have.** Open a newer `.mfpack`
(or drop it on the window) and, if a profile came from a pack of that name,
Modifile asks whether to update it in place. The update shows every difference
first; the pack's mods then follow the pack, mods you added stay, mods you took
out stay out, and nothing unchanged is downloaded again. The same works from a
profile's ⋯ menu → **Update from a pack file**, for `.mfpack`, `.mrpack` and
CurseForge pack zips alike.

**A mod that will not download can be a file instead.** Select it, and the
inspector offers **Use a file instead…**: the file someone sent you takes the
mod's place, keeping whether it was on and which side it runs on. It is managed
like any other mod; it just does not update itself.

**CurseForge mods carry their exact file.** A shared pack records each
CurseForge mod's file id, so the receiver fetches that one file directly
instead of searching the project by name. Files whose authors switched off
third-party downloads (all of FTB's, for example) are fetched from CurseForge's
CDN by default; Settings → Sources has the switch, and the receiver needs their
own CurseForge key. The app links to where to get one.

Importing never overwrites an existing profile: a second import of the same
file becomes `raiding-2`. Pass `--latest` to take the newest release of each mod
instead of the exporter's versions, and `--no-configs` when exporting to leave
your settings out.

### Held versions

An import that keeps the sender's versions (**Exactly as they had it**, or
`import` without `--latest`) holds every mod at the version they were running.
That is the point of it: a shared setup is one that was known to work together.
The consequence is that checking for updates will not move those mods, ever, and
an update check that stays quiet about it is indistinguishable from being up to
date.

So it does not stay quiet. Every check asks what the newest release is even for
a held mod, and says which ones have been overtaken:

```
  HELD     Grantapher/ValheimPlus: held at 0.9.9.15, 0.9.9.21 is out
```

The GUI marks those mods `held at 0.9.9.15 · 0.9.9.21 out`, and its update button
reads **Download these versions** rather than *Check mod versions* when every mod
in the profile is held, because that is what pressing it does.

Moving one, or all of them:

```sh
modifile versions raiding Grantapher/ValheimPlus   # every release, and what installs
modifile hold raiding Grantapher/ValheimPlus 0.9.9.21
modifile hold raiding Grantapher/ValheimPlus --latest
```

In the GUI the same choices are on each mod's version menu, including **Choose
a version…**, which lists what that mod has actually published. *More →
Take the newest for all held mods* releases the lot at once.

## Mods that were already there

Modifile never deletes a file it did not place.

**A file that is byte for byte the one a mod installs is simply taken over.**
Activating compares it with the downloaded copy, and if they match, records it
as the profile's where it stands, so a game folder you moved to another
drive, restored from a backup, or filled with the same addons by hand is not a
wall of "skipped" lines. If the whole game folder moved and the old one is
gone, Modifile follows it to the new place, and Deactivate still takes
everything out.

**Anything else, the app asks about before activating**, item by item (an
addon folder, a jar, a plugin):

- **Adopt**: it becomes part of the profile. A Minecraft jar Modrinth knows by
  its checksum becomes that Modrinth mod at that exact version, so it updates
  like any other; anything else becomes a mod from your own file, after
  checking the game's pack would install it exactly where it already is. A
  different build of a mod the profile already has is moved aside, so the
  profile's build goes in.
- **Move out**: moved into `set-aside/` in Modifile's data folder. Nothing is
  deleted.
- **Leave them**: untouched, and not asked about again until **Settings →
  Hints → Reset hints**. The app says plainly why this is a bad mix: Deactivate
  cannot take out what it did not put in, so keep hand-managed mods in a
  different folder (a profile's own folder, or another copy of the game) and
  use Activate/Deactivate only where Modifile manages everything.

The rest of this section is the CLI and the older egui window. If you modded by hand before, or
another manager left something behind, **Refresh** in the GUI (or
`modifile verify <profile>`) reports every file in your mod folders as one of:

- **intact**: placed by Modifile, unchanged
- **changed**: placed by Modifile, then edited or overwritten by a game update
- **missing**: placed by Modifile, now gone
- **foreign**: Modifile did not put it there

A foreign file that sits exactly where one of your profile's mods goes is marked
**BLOCKING**, because activating will skip that mod rather than overwrite your
file, so the mod silently would not install. Either delete the old file, or use
**Replace them and activate** / `modifile activate <profile> --force` to let
Modifile take it over.

The GUI runs this check whenever you open an active profile, not only when you
press **Refresh**. A profile whose files a game patch ate should not look
perfectly installed until someone thinks to ask.

### Putting a damaged install back

**Put these files back**, or `modifile repair <profile>`, restores every changed
or missing file to the version in the lockfile. Foreign files are never touched.

It checksums the store first, and that order matters. A deployed file is a hard
link to the stored one (the same bytes under two names), so a tool that writes
to the game's copy in place has written through into the store as well. Linking
that entry back into the game folder would only reinstall the damage. Anything
that fails its checksum is deleted and downloaded again; everything else is
restored from the copy you already have, with no download at all.

Store files are kept read-only for the same reason, so the common version of
this (something overwriting a mod file in place) fails at the write instead of
quietly corrupting the only good copy. Config files are exempt: they are seeded
as real copies and belong to the profile, because the game is supposed to
rewrite them.

Entries downloaded before checksums existed report as *unrecorded* rather than
damaged, and get a record the next time they are fetched.

## Mod loaders

Most games need something installed *into* the game before it reads mods at
all: BepInEx for Unity games, Fabric or NeoForge for Minecraft. Install the
mods without it and everything lands correctly while the game ignores all of
it, which is the most confusing way for modding to fail. So Modifile installs
loaders too, and warns at activation when one is missing.

A loader is declared in the game's pack, so adding a game means adding its
loader as well, with no new build of Modifile. Three kinds cover what exists:

```toml
# 1. `archive` — extract over the game. Most Unity modding.
[[loaders]]
id = "bepinex"
name = "BepInEx"
kind = "archive"
source = "github:BepInEx/BepInEx"      # any source Modifile supports
windows_assets = ["bepinex_win_x64_*.zip"]
linux_assets   = ["bepinex_linux_x64_*.zip"]
markers = ["BepInEx/core/BepInEx.dll", "winhttp.dll"]   # already installed?
into = ""            # subfolder to unpack into; empty means the game root
targets = ["client", "server"]   # omit for all targets

# 2. `fabric-meta` — a metadata service hands out a finished version profile,
#    so installing is writing one JSON file. No installer, no Java.
[[loaders]]
id = "fabric"
kind = "fabric-meta"
meta = "https://meta.fabricmc.net/v2"
prefix = "fabric"

# 3. `installer` — it patches the game and has to actually run. For Forge and
#    NeoForge, Modifile downloads the official installer from their own Maven
#    and runs it with Java. Where it comes from is fixed in Modifile, not the
#    pack: a pack can name a loader, never a jar to execute.
[[loaders]]
id = "neoforge"
kind = "installer"
page = "https://neoforged.net/"
```

Games that need no loader (World of Warcraft reads addons natively) simply
declare none, and the loader UI never appears.

A game with exactly one loader does not make you choose it. Installing covers
every target the profile uses, so a dedicated server gets its own copy in its
own directory. Files you have edited, configs especially, survive a reinstall.

**Which build gets installed is decided by the game, not by your computer.** A
`winhttp.dll` loader is useless to a native Linux build and essential to a
Windows one running under Proton, so Modifile looks at what is actually in the
game folder: a `.exe` means the Windows loader even on Linux, a `.x86_64` means
the Linux loader even when driven from a Windows desktop over a file share.
Only when the folder says nothing does it fall back to the host.

## Config files belong to the profile

A mod's `.dll` is immutable content and is hard-linked out of the shared store.
Its config file is the opposite: the game rewrites it on startup, you edit it,
and two profiles want different values. Hard-linking one would write your edit
straight back into the shared store and leak it into every other profile using
that mod.

So directories listed under `[state]` are profile-owned. The **first** time you
activate a profile, settings already sitting in the game folder are adopted into
it, so you do not lose the ValheimPlus config you spent an evening tuning. After
that, switching profiles captures the outgoing profile's configs into its own
keeping and restores the incoming profile's. A raiding profile and a hardcore profile can run the same
ValheimPlus build with completely different `valheim_plus.cfg` files, and
neither ever touches the other.

Defaults shipped inside a mod archive are marked `mutable = true`: copied in
only when nothing is there yet, then yours. That is also why a mod *update*
never overwrites your settings: the new default is only used if no file exists.

**Your edits are never the only copy.** The mod's pristine default stays in the
content-addressed store, immutable and keyed by artifact hash, so resetting is
always possible:

```sh
modifile config show raiding                  # what this profile keeps
modifile config reset raiding --yes           # back to the mods' defaults
modifile config import raiding --from hardcore   # copy another profile's
modifile config import raiding --from-game       # adopt what's in the game folder
modifile config import raiding --from-folder ./backup
```

`--from-game` is for an install you modded by hand before using Modifile: it
takes what's already sitting in the game folder and makes it this profile's.
The same controls are in the GUI under **CONFIGS**.

Extensions are not assumed anywhere. `[state]` captures the whole directory:
`.cfg`, Forge's `.toml`, Fabric's `.json`, nested folders, anything a mod
writes. Install rules match the config *directory* rather than a file
extension, for the same reason.

**Known limit:** a mod that stores settings outside the declared `[state]`
directories (next to its DLL, or in a file at the game root) is not covered.
Add that path to the pack's `[state] paths` to fix it, no rebuild needed.

## Mod changes are blocked while the game runs

Swapping a plugin under a live game corrupts both the game's state and ours:
the DLLs are mapped into memory, and the game rewrites its configs on exit,
which would overwrite whatever was just captured. So deploy and undeploy refuse
while the game is running, with no override flag.

A pack declares the executables that count via `processes`. That list is
authoritative rather than "anything running from the game folder", because WoW
ships `Utils/WowVoiceProxy.exe`, which outlives the game and would otherwise
block modding permanently. Packs that declare no names (Minecraft, whose
process is `javaw.exe`) fall back to folder-based detection, narrowed by
`runtimes`: a program working in the game folder only counts when it is one of
those, so a photo viewer opened on a screenshot in the instance is not taken
for the game.

### Servers on another machine

A game folder on a file share works. Point a profile at the UNC path
(`\\host\share\ValheimServer\server`) or the mount point. Two things change:

- **Deployment falls back to copying.** Hard links cannot span machines, so the
  zero-bytes-per-profile property applies to the local store only. Plugins are
  a few megabytes, so this is rarely worth caring about.
- **The running-game guard cannot see that machine.** Its process list is not
  ours. Rather than silently passing, deploy refuses with an explanation and
  requires you to state that the server is stopped: `--confirm-stopped` on the
  CLI, a checkbox on the target card in the GUI. Locally there is still no
  override, because locally we can actually check.

## Bundled packs update themselves

A pack is a bug-fixable artifact. A bundled pack you have *not* edited is
refreshed in place when a new build ships a fix. One you have edited is never
overwritten; it is reported so you know a newer version exists. "Edited" is
decided by hashing against `packs/.bundled.json`.

## The trust ladder

A public repo is not the same as auditable code. WoW addons ship Lua, so the
artifact *is* the source. Valheim plugins and Minecraft mods ship compiled
binaries, and nothing about a public repo proves the binary came from it.

| badge | meaning |
|---|---|
| **verified build** | GitHub proves this exact file was built from the public source |
| **readable source** | the mod ships as source; every file can be opened and read |
| **unverified binary** | a compiled file; the source is public but nothing proves the file matches it |
| **no licence** | a compiled file with no open-source licence to check against; refused |

Textures, fonts and sounds are opaque but inert, and do not demote a mod. Only
files that can *execute* code you cannot read do.

Every artifact's SHA-256 is pinned in the profile's lockfile, so a release asset
quietly re-uploaded under the same tag is detected.

## Where mods come from

| source | key needed | notes |
|---|---|---|
| **GitHub** | no | release assets; build attestations checkable |
| **GitLab** | no | gitlab.com and self-hosted |
| **Gitea / Forgejo** | no | Codeberg and self-hosted |
| **Modrinth** | no | publishes each project's source repository |
| **Thunderstore** | no | where BepInEx games' mods are: Valheim, R.E.P.O. |
| **GameBanana** | no | Source games (TF2, Half-Life 2, Garry's Mod) and many others; see below |
| **CurseForge** | **yours** | see below |
| **Nexus Mods** | **yours**, to download | Cyberpunk 2077 and many others. Search and collections need no key; a free account downloads through the website's "Mod Manager Download" button, which Modifile can open (Settings → Sources) |

Paste a URL from any of them, or use a short id:

```sh
modifile add wow-main WeakAuras/WeakAuras2           # GitHub (the default)
modifile add mc modrinth:sodium
modifile add mc https://modrinth.com/mod/lithium
modifile add x gitlab:group/project
modifile add x https://codeberg.org/owner/repo
modifile add x gitea:git.example.com/owner/repo      # self-hosted
modifile add repo-main thunderstore:Zehs/REPOLib
modifile add repo-main https://thunderstore.io/c/repo/p/Zehs/REPOLib/
modifile add tf2-main gamebanana:26852
modifile add tf2-main https://gamebanana.com/mods/26852
```

### GameBanana

A GameBanana mod has files rather than versions, and two files side by side
are as often variants (a colour and a plain build of one HUD) as old and new.
So each file is offered as a version, newest first: the newest installs, a new
upload shows up as an update, and to use the other variant you pick it in the
mod's versions like any other, which holds it there. Files GameBanana's own
virus scan has not cleared are not offered.

### Finding a mod

```sh
modifile search auction --profile wow-main
```

Which index is searched is a property of the game, declared in its pack. For
Minecraft that is Modrinth; **for World of Warcraft it is GitHub**, because
Modrinth carries no WoW addons and the addons Modifile can install are exactly
the ones publishing GitHub releases. Results are marked `[no releases]` when
nothing installable is published, and each one shows where its source lives, so
search also answers "what is this mod's repository?".

### CurseForge

Supported, but on CurseForge's terms rather than ours:

- **You supply the key.** Overwolf issues them after a human review and forbids
  sharing, so an open-source binary cannot carry one. `modifile auth
  --curseforge <key>`, or Settings in the GUI.
- **Some mods cannot be fetched at all.** Authors can switch off third-party
  distribution; the API then returns no download URL. No key changes that.
- **Nothing to audit.** CurseForge publishes no licence or source through its
  API, so its mods usually land on the bottom rung and are refused unless you
  tick *"Allow mods with no public source code"*.

For most mods, searching Modrinth or GitHub finds the same thing without any of
that.

### Sending a Minecraft pack to someone without Modifile (Prism Launcher)

A `.mfpack` needs Modifile on the other end, and Modifile then needs the
official Minecraft launcher. [Prism Launcher](https://prismlauncher.org/) does
the whole job itself: it signs in with a Microsoft account and downloads
Minecraft, Java and the mod loader. So for a friend who has neither, export the
profile as a Prism instance:

```sh
modifile export "Homestead" --prism          # -> Homestead (Prism).zip
```

or the profile's ⋯ menu → **Export for Prism Launcher…**. They open Prism,
**Add Instance → Import**, and pick the zip. It holds the Minecraft version and
loader, your memory setting and picture, and a game folder with exactly what
Play would install (the same plan, so the two cannot drift) plus your newest
settings. The mods travel as files, not links: no CurseForge key and nothing to
resolve on their end, at the cost of a zip as big as the mods.

## Modifile updates itself

Modifile checks its own GitHub releases when it starts, and offers a newer
version if one is published. One conditional request, cached like everything
else, and silent when there is nothing new.

```sh
modifile selfupdate --check                  # is there anything newer?
modifile selfupdate --yes                    # install it
modifile selfupdate --check-on-startup false # stop looking
modifile selfupdate --automatic true         # install without asking
```

In the app a button appears in the status bar, *"Update to Modifile
1.3"*, then *"Restart to use 1.3"*, and Settings → Updates has both
switches and a **Check now**.

**Moving to the new app is an ordinary update.** The Tauri app is published as
`modifile-gui` (`.exe` on Windows; on Linux, an AppImage under that name), the
name every install already has, so an older copy updates straight onto it:
same folder, same shortcuts, same data. Run from an AppImage, the update
replaces the AppImage file you started, under whatever name you saved it as.
(It used to try to write inside the AppImage's own read-only mount and fail.)
Downloads have an hour, not a minute:
a stall is what fails one, not a slow line.

**It stays updatable even when the window cannot open.** Before the window is
created, the app checks for Microsoft Edge WebView2 and offers to install it
(per user, no administrator prompt) if it is missing. If a release ever crashes
on start, a plain Windows dialog says so, saves the details to
`app-crash.log` in the data folder, and offers to install the newest version
through the command-line `modifile` beside it. Nobody has to download Modifile
again by hand.

**Checking is on by default; installing is not.** Replacing the program someone
is running is not a thing to do on a default, so it asks. Turn on *Install them
without asking* and it stops asking.

**It is verified before anything is replaced.** GitHub publishes a SHA-256 for
every release asset through its API, and the release carries a `SHA256SUMS.txt`;
both are checked. A release publishing neither is refused rather than installed
on trust. What that proves is that the bytes are the ones GitHub is serving,
not that they are benign. Nothing downloaded can prove that, and this project
does not tell that lie about mods either.

**A failed update leaves the working copy alone.** The new binary is written
beside the old one and swapped in by rename; if the swap fails halfway the
previous binary is put back. Windows will not delete a running executable, so
the old one is parked aside and cleared on the next launch. Your profiles,
mods, downloads and settings are never touched by an update.

### Publishing one (for whoever maintains this)

```sh
# 1. The crate version and the tag must agree.
#    Edit workspace.package.version in Cargo.toml to 1.2.0
git commit -am "1.2"
git tag v1.2 && git push origin v1.2

# 2. The workflow builds both platforms and opens a DRAFT release.
# 3. Check the archives, edit the notes, press Publish.
```

Nobody is offered an update until you press Publish. Drafts are invisible to
the API, which is the point of building them as drafts.

**The version in `Cargo.toml` must match the tag.** Modifile decides whether it
is out of date by comparing its built-in version against the newest published
tag, so a binary built from `0.1.0` and released as `v1.1` believes it is
permanently behind itself and re-offers the same update for ever. The release
workflow refuses to build a tag that disagrees, so this cannot ship by accident.

## Play

Some people want a launcher. The obvious way to build one (put the mods in the
game folder, take them out when the game closes) is also a bad one: a crash, a
power cut, or simply closing Modifile leaves the install modified.

Other launchers do not have this problem because **they do not revert anything.
They redirect.** r2modman never puts mods in the game folder at all; it starts
the game with `--doorstop-target-assembly <profile>/BepInEx/…`, and BepInEx
reads its plugins and configs from there. Prism does the same for Minecraft
with `gameDir`. The install stays vanilla permanently, so there is nothing to
undo and a power cut costs nothing.

Modifile does that:

```sh
modifile play raiding      # give this profile its own folder, point the game at it
```

| | what happens | game install |
|---|---|---|
| **Activate** | mods go into the game folder and stay | modified until you deactivate |
| **▶ Play** | the profile gets its own folder; the game is pointed at it for that run | **never touched** |

**Instances are nearly free here.** Other launchers duplicate mod files per
profile. Modifile deploys by hard link from one content-addressed store, so ten
instances of the same 900 MB pack cost 900 MB and some directory entries; a
real 91-mod pack measures *909 MB on disk, 0 duplicated*. The only per-instance
data is saves and configs, which you wanted separate anyway.

**One file does go into the game folder**, and only one: the injector. A
doorstop shim is a DLL the game loads by name at startup, so it cannot live
anywhere else. It does nothing on its own: started from Steam or a shortcut,
the game finds a doorstop that has not been told to do anything and runs
vanilla. Minecraft needs not even that.

Measured on a real R.E.P.O. pack:

```
game folder        instance
REPO.exe           BepInEx/core/      18 files
winhttp.dll        BepInEx/plugins/  932 files
doorstop_config.ini  …               954 total
```

### Which games can do this

| game | Play | why |
|---|---|---|
| **Valheim, R.E.P.O.** | yes | BepInEx, via UnityDoorstop |
| **Minecraft** | yes | the launcher takes a `gameDir` per profile |
| **World of Warcraft** | **no** | addons must live in `Interface/AddOns`; there is no redirection |

A game that cannot be instanced gets **no Play button**, and says why. Giving it
one would mean modifying the install and putting it back, exactly the design
this replaced.

For Minecraft the profile's own folder *is* the instance, and the launcher
entry Modifile writes selects the profile's loader build, not
`latest-release`, which earlier builds left behind and which quietly launched
vanilla. The launcher owns the process, so Play opens the launcher with that
entry ready.

**Modifile will not start a game unmodded and say nothing.** Play on a profile
that has not been set up refuses rather than launching vanilla and letting you
find out twenty minutes later.

### How a game gets started

Steam first, where it applies. That keeps Proton, cloud saves and the overlay,
all of which running the executable directly would lose. Otherwise the pack may
name an executable *inside the game folder you chose*:

```toml
[[targets]]
launch = ["Wow.exe", "World of Warcraft.app"]   # first one that exists wins
```

**A pack may not name a command.** Packs are data contributed by strangers and
cannot execute anything; that rule does not get relaxed for a Play button. A
pack-declared path may not be absolute, may not contain `..`, may not carry a
drive letter, and must still resolve inside the game directory after symlinks
are followed; there is a test asserting the bundled packs stay on the right
side of that line.

A free-form command line is a **user** setting, kept in `launch.json` and never
readable from a pack. That is the escape hatch for a game whose launcher lives
elsewhere. Minecraft's does, so its pack declares nothing and says so:

```sh
modifile play mc --set-command "java -jar /path/to/launcher.jar"
```

## Modpacks

**A modpack is a profile somebody else assembled.** It carries exactly what a
profile holds (a game version, a loader, a pinned mod list and a tree of config
files), so importing one writes a profile and stops. The mods are fetched by the
next `modifile update`, through the same resolve, verify and trust path every
other mod takes. A pack gets no shortcut past the trust ladder for arriving in
bulk.

```sh
modifile pack search "optimized" --game minecraft   # find one
modifile pack info <file|link|id>                   # what's in it, importing nothing
modifile pack add <file|link|id>                    # -> a profile
modifile update <that profile>                      # download its mods
modifile activate <that profile>                    # put them in the game
```

Three formats, and the differences are the stores' choices rather than ours:

| format | games | key needed |
|---|---|---|
| **Modrinth `.mrpack`** | Minecraft | no |
| **Thunderstore** | any BepInEx game (Valheim, R.E.P.O.) | no |
| **CurseForge** | Minecraft | **yours** |

A source is a file you downloaded, a link you copied, or an id that
`pack search` printed:

```sh
modifile pack add ./Fabulously.Optimized-v15.mrpack
modifile pack add https://modrinth.com/modpack/fabulously-optimized/version/9TjRcKTW
modifile pack add modrinth:fabulously-optimized          # newest version
modifile pack add thunderstore:Blazed/REPO_The_God_Pack
modifile pack add curseforge:1075252
modifile pack add 0193a8f2-5c1e-7d4b-9f00-1a2b3c4d5e6f --game repo   # r2modman code
```

**r2modman profile codes.** The code r2modman, Thunderstore Mod Manager or Gale
gives you for "export profile as code" works too. A code doesn't say which game
it is for, so the CLI needs `--game` (the app knows from the page you're on).
The mods that were switched on come over at their exact versions, with the
profile's config files; executables in a code are refused, as r2modman does.

**Why the pinned versions matter.** A pack names an exact build of every mod,
because that is the combination its author actually ran. Modifile keeps those
pins, so `modifile update` will not quietly walk a 90-mod pack forward one mod
at a time into a combination nobody has tested. The mod list says which pins
newer releases have passed, and `modifile hold <profile> <mod> --latest` takes
one when you want it.

A pack's own files (CurseForge and Modrinth call it `overrides/`, Thunderstore
just ships them) are installed by the game pack's ordinary rules. Its configs
become profile state you can edit, and two profiles from two packs keep two
different sets.

### Thunderstore packs and the trust ladder

Most Thunderstore mods for Unity games are compiled DLLs with no published
source and no licence. There is genuinely nothing to check, so the default
policy refuses them, and a 90-mod R.E.P.O. pack will mostly not install until
you say otherwise:

```sh
modifile trust                             # what is currently allowed
modifile trust --allow-no-source true      # accept binaries nobody can audit
```

That is a real decision, not a formality, which is why it is a separate command
rather than a flag buried in the import. The GUI has the same switch in
Settings.

### Known limits

- CurseForge and Modrinth pack formats are Minecraft-only by definition
  (`manifestType: "minecraftModpack"`, and `.mrpack` defines only Minecraft).
  Thunderstore's format is the one that carries packs for other games.
- Thunderstore's API serves one version at a time and rate-limits hard.
  Modifile holds its own concurrency down and retries with backoff, which is why
  importing a large pack takes a few seconds longer than it looks like it should.
- Dependencies are added when *you* add a mod. A pack's own list is taken as
  its author wrote it; nothing here second-guesses what a pack chose.

## What it deliberately does not do

- **No Nexus.** It gates download links behind a premium account, so there is
  nothing a client like this can fetch. CurseForge *is* supported now, on its
  own terms: you supply the key, and some mods still cannot be fetched at all.
- **Required dependencies only, and only from the indexes that declare them**
  (Modrinth and CurseForge). Optional ones are never added on their own, and a
  version range a mod declares is not solved for; the newest build for your
  game version and loader is taken.
- **Attestation checking is API-based, not full offline Sigstore verification.**
  The certificate chain and transparency log are not yet verified locally.

## Safety properties

- Files are removed only when size and mtime still match what was deployed. A
  file a game patch overwrote is left alone and reported, never deleted.
- A destination that already holds a file we did not place is skipped and
  reported, not clobbered, unless `--force`.
- Archive extraction rejects absolute paths, `..`, and drive letters (zip-slip).
- A pack may name an executable to launch, but only inside the game directory
  you chose, and only after canonicalisation, so a symlink out of the tree is
  refused too. A command line can only ever come from you.
- The GitHub token is sent to GitHub hosts and nowhere else. It used to travel
  with every download, including to CurseForge and Modrinth CDNs.
- Deployment state lives outside the game directory, so a game update or a Steam
  file verification cannot destroy the bookkeeping along with the mods.
- Game packs are pure data and cannot execute anything.

## Layout

```
crates/modifile-core/  engine, packs, store, deploy, trust, modpacks, sources
  install.rs             own folders vs. the game's folder, per target
  minecraft.rs           version list, server jars, Java, Forge/NeoForge installers
  resolve.rs             adding with dependencies, version compatibility
  packupdate.rs          moving a modpack profile to a newer pack version
crates/modifile-cli/   the `modifile` command
crates/modifile-app/   the Tauri app: Rust commands + a Svelte front end in ui/
crates/modifile-gui/   egui desktop app, until modifile-app replaces it
  main.rs                state, background work, the profile page
  shell.rs               game rail, game grid, a game's page
  browse.rs  detail.rs   finding mods, and the page about one
  art.rs                 icons and screenshots, cached and switchable
packs/                 bundled game packs
```

`cargo test` runs over 220 tests, including ones that exercise the bundled packs
directly: flavor selection, client/server routing, zip-slip rejection,
modpack override routing, and the refusal to let a pack name an executable
outside the game folder.

## License

Modifile is licensed under the [PolyForm Noncommercial License 1.0.0](LICENSE):
free to use, change and share for any noncommercial purpose. Commercial use
needs separate permission from the author.
