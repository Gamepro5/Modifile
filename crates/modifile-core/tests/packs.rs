//! The bundled packs are data, so they need tests like any other data. These
//! pin the behaviour that is easy to get silently wrong: picking the right
//! asset for a game flavor, and routing archive contents to the right folder.

use modifile_core::pack::{CompiledPack, Pack};
use modifile_core::BUNDLED_PACKS;

fn pack(name: &str) -> CompiledPack {
    let (_, body) = BUNDLED_PACKS
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("no bundled pack named {name}"));
    let parsed: Pack = toml::from_str(body).expect("pack parses");
    CompiledPack::new(parsed).expect("pack compiles")
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn every_bundled_pack_loads() {
    for (name, _) in BUNDLED_PACKS {
        let p = pack(name);
        assert!(!p.pack.targets.is_empty(), "{name} has no targets");
        assert!(!p.pack.install.is_empty(), "{name} has no install rules");
    }
}

// --- World of Warcraft ----------------------------------------------------

/// Every bundled WoW game, in bundling order.
const WOW_PACKS: [&str; 4] = [
    "wow.toml",
    "wow-classic-era.toml",
    "wow-classic.toml",
    "wow-forever.toml",
];

#[test]
fn wow_retail_refuses_classic_builds() {
    let wow = pack("wow.toml");
    let retail = wow.target("client").unwrap();
    let assets = names(&["WeakAuras-5.20.1.zip", "WeakAuras-5.20.1-classic.zip"]);

    let chosen = wow.select_asset(&assets, retail).expect("retail asset");
    assert_eq!(assets[chosen], "WeakAuras-5.20.1.zip");
}

#[test]
fn wow_classic_era_prefers_its_own_flavor() {
    let era = pack("wow-classic-era.toml");
    let classic = era.target("client").unwrap();
    let assets = names(&["WeakAuras-5.20.1.zip", "WeakAuras-5.20.1-classic.zip"]);

    let chosen = era.select_asset(&assets, classic).expect("classic asset");
    assert_eq!(assets[chosen], "WeakAuras-5.20.1-classic.zip");
}

#[test]
fn wow_forever_prefers_its_own_flavor() {
    let forever = pack("wow-forever.toml");
    let client = forever.target("client").unwrap();
    let assets = names(&[
        "BigWigs-v427.9-classic.zip",
        "BigWigs-v427.9-forever.zip",
        "BigWigs-v427.9-mists.zip",
        "BigWigs-v427.9.zip",
    ]);

    let chosen = forever.select_asset(&assets, client).expect("forever asset");
    assert_eq!(assets[chosen], "BigWigs-v427.9-forever.zip");

    // An addon with one multi-TOC zip for every flavor still installs.
    let single = names(&["Questie-11.0.0-classic.zip", "Questie-11.0.0.zip"]);
    let chosen = forever.select_asset(&single, client).expect("unsuffixed zip");
    assert_eq!(single[chosen], "Questie-11.0.0.zip");
}

#[test]
fn other_wow_games_refuse_forever_builds() {
    // `-forever.zip` sorts before the unsuffixed retail zip, so without the
    // reject, Retail would pick the Forever build of any addon that ships one.
    let assets = names(&["BigWigs-v427.9-forever.zip", "BigWigs-v427.9.zip"]);
    for name in ["wow.toml", "wow-classic-era.toml", "wow-classic.toml"] {
        let p = pack(name);
        let client = p.target("client").unwrap();
        let chosen = p.select_asset(&assets, client).expect("an asset");
        assert_eq!(assets[chosen], "BigWigs-v427.9.zip", "{name}");
    }
}

#[test]
fn wow_rejects_nolib_and_source_archives() {
    let wow = pack("wow.toml");
    let retail = wow.target("client").unwrap();
    let assets = names(&["Details-1.0-nolib.zip", "Details-1.0.zip"]);

    let chosen = wow.select_asset(&assets, retail).unwrap();
    assert_eq!(assets[chosen], "Details-1.0.zip");

    // Nothing usable at all is a miss, not a wrong pick.
    assert!(wow
        .select_asset(&names(&["Details-1.0-nolib.zip"]), retail)
        .is_none());
}

#[test]
fn wow_addon_folders_land_under_interface_addons() {
    let wow = pack("wow.toml");
    let retail = wow.target("client").unwrap();

    let rule = wow
        .rule_for("WeakAuras/Core.lua", "client")
        .expect("addon file matches a rule");
    let dest = wow
        .destination_for("WeakAuras/Core.lua", retail, rule)
        .unwrap();
    assert_eq!(
        dest,
        std::path::Path::new("Interface/AddOns")
            .join("WeakAuras")
            .join("Core.lua")
    );
}

#[test]
fn wow_ignores_root_level_readmes() {
    let wow = pack("wow.toml");
    assert!(wow.rule_for("README.md", "client").is_none());
}

#[test]
fn wow_flavors_are_separate_games() {
    // Retail, Classic Era, progression Classic and Forever target different
    // APIs, and an addon built for one will not run on another. Modelling them
    // as targets of one game let a single profile install the same addon list
    // into all of them.
    let ids: Vec<&str> = WOW_PACKS
        .iter()
        .map(|n| {
            let p = pack(n);
            Box::leak(p.pack.game.id.clone().into_boxed_str()) as &str
        })
        .collect();
    assert_eq!(ids, vec!["wow", "wow-classic-era", "wow-classic", "wow-forever"]);

    for name in WOW_PACKS {
        let p = pack(name);
        assert_eq!(
            p.pack.targets.len(),
            1,
            "{name} should be one game with one client, not several flavors"
        );
    }
}

#[test]
fn wow_allows_changes_while_the_game_runs() {
    // Addons are Lua read at load time, so blocking mid-session is nuisance
    // rather than safety. Valheim is the opposite: its plugins are mapped DLLs.
    for name in WOW_PACKS {
        assert!(
            pack(name).pack.running.allow_changes,
            "{name} should allow mod changes while running"
        );
    }
    assert!(!pack("valheim.toml").pack.running.allow_changes);
    assert!(!pack("minecraft.toml").pack.running.allow_changes);
}

#[test]
fn wow_unpacks_zips() {
    assert!(pack("wow.toml").should_unpack("WeakAuras-5.20.1.zip"));
}

// --- Valheim --------------------------------------------------------------

#[test]
fn valheim_flat_dll_goes_to_plugins() {
    let valheim = pack("valheim.toml");
    let client = valheim.target("client").unwrap();

    let rule = valheim.rule_for("Mod.dll", "client").expect("dll rule");
    let dest = valheim.destination_for("Mod.dll", client, rule).unwrap();
    assert_eq!(dest, std::path::Path::new("BepInEx/plugins").join("Mod.dll"));
}

#[test]
fn valheim_nested_bepinex_tree_is_preserved() {
    let valheim = pack("valheim.toml");
    let client = valheim.target("client").unwrap();

    let path = "BepInEx/plugins/Author-Mod/Mod.dll";
    let rule = valheim.rule_for(path, "client").expect("nested rule");
    let dest = valheim.destination_for(path, client, rule).unwrap();
    assert_eq!(
        dest,
        std::path::Path::new("BepInEx/plugins")
            .join("Author-Mod")
            .join("Mod.dll")
    );
}

#[test]
fn valheim_server_is_a_real_target_sharing_the_client_layout() {
    let valheim = pack("valheim.toml");
    let server = valheim.target("server").unwrap();
    assert_eq!(server.kind, modifile_core::TargetKind::Server);

    // The same rule applies, so one profile covers both sides.
    let rule = valheim.rule_for("Mod.dll", "server").expect("server rule");
    let dest = valheim.destination_for("Mod.dll", server, rule).unwrap();
    assert_eq!(dest, std::path::Path::new("BepInEx/plugins").join("Mod.dll"));
}

#[test]
fn valheim_takes_a_bare_dll_asset_without_unpacking_it() {
    let valheim = pack("valheim.toml");
    let client = valheim.target("client").unwrap();
    let assets = names(&["Mod.dll"]);

    assert!(valheim.select_asset(&assets, client).is_some());
    assert!(!valheim.should_unpack("Mod.dll"));
}

#[test]
fn valheim_can_install_its_mod_loader() {
    // The failure this prevents: mods install perfectly into BepInEx/plugins,
    // BepInEx is not there, and the game silently loads none of them. That is
    // the most confusing possible outcome, so the loader is installable here.
    let valheim = pack("valheim.toml");
    let bepinex = valheim
        .loader("bepinex")
        .expect("Valheim must be able to install BepInEx");

    assert_eq!(bepinex.kind, modifile_core::pack::LoaderKind::Archive);
    assert!(!bepinex.source.is_empty(), "needs somewhere to get it from");
    assert!(
        !bepinex.markers.is_empty(),
        "needs a way to tell whether it is already installed"
    );
    // One build per operating system, and all three must be covered.
    assert!(!bepinex.windows_assets.is_empty());
    assert!(!bepinex.linux_assets.is_empty());
}

#[test]
fn minecraft_loaders_split_installable_from_manual() {
    let mc = pack("minecraft.toml");
    use modifile_core::pack::LoaderKind;

    // Fabric and Quilt publish a metadata service, so Modifile installs them.
    assert_eq!(mc.loader("fabric").unwrap().kind, LoaderKind::FabricMeta);
    assert_eq!(mc.loader("quilt").unwrap().kind, LoaderKind::FabricMeta);
    // Forge and NeoForge patch the game, so we point at their installer.
    assert_eq!(mc.loader("neoforge").unwrap().kind, LoaderKind::Installer);
    assert!(!mc.loader("neoforge").unwrap().page.is_empty());
}

#[test]
fn valheim_configs_are_profile_owned() {
    let valheim = pack("valheim.toml");
    assert!(
        valheim.pack.state.paths.contains(&"config".to_string()),
        "BepInEx rewrites configs, so the profile must own that directory"
    );
}

#[test]
fn valheim_installs_configs_whatever_the_extension() {
    // Regression: matching `*.cfg` meant a mod shipping config/MyMod.json
    // matched no rule at all and was silently not installed. BepInEx's
    // convention is .cfg but mods ship json, yml, ini and subfolders.
    let valheim = pack("valheim.toml");
    let client = valheim.target("client").unwrap();

    for path in [
        "BepInEx/config/MyMod.cfg",
        "BepInEx/config/MyMod.json",
        "BepInEx/config/MyMod.yml",
        "BepInEx/config/nested/deeper.ini",
    ] {
        let rule = valheim
            .rule_for(path, "client")
            .unwrap_or_else(|| panic!("no rule matched {path}"));
        assert!(rule.mutable, "{path} must be treated as editable state");
        assert!(
            valheim.destination_for(path, client, rule).is_some(),
            "{path} must resolve to a destination"
        );
    }
}

#[test]
fn valheim_config_files_are_never_hardlinked() {
    // The bug this guards: a hard-linked config means the game writes the
    // user's edit straight back into the shared content-addressed store.
    let valheim = pack("valheim.toml");
    let rule = valheim
        .rule_for("BepInEx/config/valheim_plus.cfg", "client")
        .unwrap();
    assert!(rule.mutable);

    // A plugin binary is the opposite: immutable, so it links.
    let dll = valheim.rule_for("Mod.dll", "client").unwrap();
    assert!(!dll.mutable);
}

#[test]
fn valheim_ignores_thunderstore_packaging_files() {
    // Thunderstore archives carry these at the root; none belong in a game.
    let valheim = pack("valheim.toml");
    for junk in ["manifest.json", "icon.png", "README.md", "CHANGELOG.md"] {
        assert!(
            valheim.rule_for(junk, "client").is_none(),
            "{junk} is packaging metadata and must not be installed"
        );
    }
}

// --- Minecraft ------------------------------------------------------------

#[test]
fn minecraft_prefers_the_jar_and_rejects_sources() {
    let mc = pack("minecraft.toml");
    let client = mc.target("client").unwrap();
    let assets = names(&["sodium-0.5.8-sources.jar", "sodium-0.5.8.jar"]);

    let chosen = mc.select_asset(&assets, client).unwrap();
    assert_eq!(assets[chosen], "sodium-0.5.8.jar");
}

#[test]
fn minecraft_jars_are_installed_unopened() {
    // A .jar is a zip. Sniffing file magic would wrongly explode it into the
    // mods folder, which is exactly why unpacking is declared per pack.
    assert!(!pack("minecraft.toml").should_unpack("sodium-0.5.8.jar"));
}

#[test]
fn minecraft_shaderpacks_are_client_only() {
    let mc = pack("minecraft.toml");
    let path = "shaderpacks/BSL.zip";

    assert!(mc.rule_for(path, "client").is_some());
    assert!(
        mc.rule_for(path, "server").is_none(),
        "a dedicated server has no renderer and must not receive shaderpacks"
    );
}

#[test]
fn minecraft_mods_reach_both_sides() {
    let mc = pack("minecraft.toml");
    for target_id in ["client", "server"] {
        let target = mc.target(target_id).unwrap();
        let rule = mc.rule_for("sodium.jar", target_id).expect("jar rule");
        let dest = mc.destination_for("sodium.jar", target, rule).unwrap();
        assert_eq!(dest, std::path::Path::new("mods").join("sodium.jar"));
    }
}

#[test]
fn minecraft_configs_are_profile_owned_and_not_cfg_files() {
    // Forge writes config/*.toml, Fabric writes config/*.json. Directory-based
    // matching is the only thing that covers both.
    let mc = pack("minecraft.toml");
    assert!(mc.pack.state.paths.contains(&"config".to_string()));

    for path in ["config/forge-client.toml", "config/sodium-options.json"] {
        let rule = mc
            .rule_for(path, "client")
            .unwrap_or_else(|| panic!("no rule matched {path}"));
        assert!(rule.mutable, "{path} must be editable state");
    }
}

#[test]
fn minecraft_client_and_server_reject_each_others_builds() {
    let mc = pack("minecraft.toml");
    let assets = names(&["mod-1.0-client.jar", "mod-1.0-server.jar"]);

    let client = mc.select_asset(&assets, mc.target("client").unwrap()).unwrap();
    assert_eq!(assets[client], "mod-1.0-client.jar");

    let server = mc.select_asset(&assets, mc.target("server").unwrap()).unwrap();
    assert_eq!(assets[server], "mod-1.0-server.jar");
}

// --- modpack overrides ------------------------------------------------------
//
// A modpack's overrides/ tree is routed by the same install rules as any other
// archive, which is the whole reason importing one needs no new deploy code.
// These pin that routing, because getting it wrong is silent: files simply do
// not appear, and the game starts with the wrong settings rather than failing.

/// Where one archive path ends up for one target, or `None` if nothing claims it.
fn place(mc: &CompiledPack, path: &str, target: &str) -> Option<(std::path::PathBuf, bool)> {
    let t = mc.target(target).unwrap();
    let rule = mc.rule_for(path, target)?;
    let dest = mc.destination_for(path, t, rule)?;
    Some((dest, rule.mutable))
}

#[test]
fn modpack_overrides_land_where_the_pack_meant_them() {
    let mc = pack("minecraft.toml");
    let sep = std::path::MAIN_SEPARATOR.to_string();

    let cases = [
        // Jars in a pack's overrides are mods like any other: linked, tracked,
        // and removed again on deactivate.
        ("overrides/mods/extra.jar", "mods/extra.jar", false),
        // Configs are the profile's to edit.
        ("overrides/config/sodium.json", "config/sodium.json", true),
        ("overrides/resourcepacks/faithful.zip", "resourcepacks/faithful.zip", false),
        ("overrides/shaderpacks/bsl.zip", "shaderpacks/bsl.zip", false),
        // Everything else a pack ships lands at the game root.
        ("overrides/options.txt", "options.txt", true),
        ("overrides/kubejs/server_scripts/s.js", "kubejs/server_scripts/s.js", true),
        ("overrides/defaultconfigs/x.toml", "defaultconfigs/x.toml", true),
    ];

    for (path, want, mutable) in cases {
        let (dest, is_mutable) = place(&mc, path, "client")
            .unwrap_or_else(|| panic!("nothing claimed {path}"));
        assert_eq!(dest, std::path::PathBuf::from(want.replace('/', &sep)), "{path}");
        assert_eq!(is_mutable, mutable, "{path} mutability");
    }
}

#[test]
fn a_packs_index_is_not_installed() {
    // The manifest describes the pack; it is not part of the game.
    let mc = pack("minecraft.toml");
    for path in ["manifest.json", "modrinth.index.json"] {
        assert!(
            mc.rule_for(path, "client").is_none(),
            "{path} should not be installed into the game folder"
        );
    }
}

#[test]
fn side_specific_overrides_stay_on_their_own_side() {
    // The trap this guards: the general config rule carries no target, so
    // without the side-specific rules coming first, a client-only config would
    // be planted on a dedicated server.
    let mc = pack("minecraft.toml");

    assert!(place(&mc, "client-overrides/config/gui.json", "client").is_some());
    assert!(
        place(&mc, "client-overrides/config/gui.json", "server").is_none(),
        "a client override must never reach the server"
    );

    assert!(place(&mc, "server-overrides/server.properties", "server").is_some());
    assert!(
        place(&mc, "server-overrides/server.properties", "client").is_none(),
        "a server override must never reach the client"
    );

    // And they still route by kind, rather than all landing at the root.
    let sep = std::path::MAIN_SEPARATOR.to_string();
    let (dest, _) = place(&mc, "client-overrides/mods/clientonly.jar", "client").unwrap();
    assert_eq!(dest, std::path::PathBuf::from("mods/clientonly.jar".replace('/', &sep)));
}

// --- BepInEx as a modpack dependency ----------------------------------------
//
// Thunderstore modpacks list BepInEx as an ordinary dependency, so its package
// arrives through the same path as any mod. Getting this wrong is silent in the
// worst way: every file installs, and the game then loads no mods at all.

#[test]
fn bepinex_core_never_lands_in_plugins() {
    for name in ["repo.toml", "valheim.toml"] {
        let p = pack(name);
        let target = p.pack.targets[0].clone();
        let sep = std::path::MAIN_SEPARATOR.to_string();

        // The Thunderstore BepInExPack nests everything under BepInExPack/.
        let cases = [
            ("BepInExPack/BepInEx/core/BepInEx.dll", "BepInEx/core/BepInEx.dll"),
            ("BepInExPack/BepInEx/core/0Harmony.dll", "BepInEx/core/0Harmony.dll"),
            ("BepInExPack/BepInEx/core/Mono.Cecil.dll", "BepInEx/core/Mono.Cecil.dll"),
            // The shim that actually starts BepInEx sits beside the game exe.
            ("BepInExPack/winhttp.dll", "winhttp.dll"),
            ("BepInExPack/doorstop_config.ini", "doorstop_config.ini"),
        ];

        for (archive_path, want) in cases {
            let rule = p
                .rule_for(archive_path, &target.id)
                .unwrap_or_else(|| panic!("{name}: nothing claimed {archive_path}"));
            let dest = p
                .destination_for(archive_path, &target, rule)
                .unwrap_or_else(|| panic!("{name}: no destination for {archive_path}"));
            assert_eq!(
                dest,
                std::path::PathBuf::from(want.replace('/', &sep)),
                "{name}: {archive_path} went to the wrong place"
            );
        }
    }
}

#[test]
fn thunderstore_packaging_files_are_not_installed() {
    // Every Thunderstore package carries these. None belong in a game folder.
    for name in ["repo.toml", "valheim.toml"] {
        let p = pack(name);
        let target = p.pack.targets[0].id.clone();
        for junk in ["manifest.json", "icon.png", "README.md", "CHANGELOG.md"] {
            assert!(
                p.rule_for(junk, &target).is_none(),
                "{name}: {junk} should not be installed"
            );
        }
    }
}

#[test]
fn repo_content_bundles_keep_their_folders() {
    // MoreHead cosmetics are found by scanning for a Decorations/ directory
    // under plugins. Flattening them is how every one of them stops loading.
    let p = pack("repo.toml");
    let target = p.target("client").unwrap();
    let sep = std::path::MAIN_SEPARATOR.to_string();

    for (archive_path, want) in [
        ("Decorations/Alex_head.hhh", "BepInEx/plugins/Decorations/Alex_head.hhh"),
        ("DecapitatedMonsters.repobundle", "BepInEx/plugins/DecapitatedMonsters.repobundle"),
    ] {
        let rule = p
            .rule_for(archive_path, "client")
            .unwrap_or_else(|| panic!("nothing claimed {archive_path}"));
        let dest = p.destination_for(archive_path, target, rule).unwrap();
        assert_eq!(dest, std::path::PathBuf::from(want.replace('/', &sep)));
    }
}

// --- launching --------------------------------------------------------------

#[test]
fn a_pack_never_names_anything_outside_the_game_folder() {
    // The safety line for the Play button: a pack may point at a file inside
    // the folder the user chose, and nothing else. This asserts the bundled
    // packs stay on the right side of it, so a careless edit is caught here
    // rather than by someone's antivirus.
    for (name, _) in BUNDLED_PACKS {
        let p = pack(name);
        for target in &p.pack.targets {
            for entry in &target.launch {
                assert!(
                    !entry.contains("..")
                        && !entry.starts_with('/')
                        && !entry.starts_with('\\')
                        && entry.chars().nth(1) != Some(':'),
                    "{name}: `{entry}` escapes the game folder"
                );
                // A command line is not a path, and this is the field that
                // must never become one.
                assert!(
                    !entry.contains(' ') || entry.ends_with(".app"),
                    "{name}: `{entry}` looks like a command, not an executable path"
                );
            }
        }
    }
}

#[test]
fn every_game_can_be_started_somehow() {
    // Either Steam knows it, or the pack names an executable. A game with
    // neither is one whose Play button can only ever be greyed out, which is
    // worth knowing when the pack is written rather than when it is used.
    for (name, _) in BUNDLED_PACKS {
        let p = pack(name);
        let client = p
            .pack
            .targets
            .iter()
            .find(|t| t.kind == modifile_core::TargetKind::Client);
        let Some(client) = client else { continue };

        let startable = client.steam.is_some() || !client.launch.is_empty();
        // Minecraft is the honest exception: its launcher lives outside the
        // game directory, so there is nothing a pack is allowed to name.
        if *name == "minecraft.toml" {
            assert!(
                !startable,
                "minecraft's launcher is outside the game folder; if that changed, \
                 update this test and the pack together"
            );
            continue;
        }
        // So is The Sims 4: its folder is the user folder in Documents, the
        // executable is in the install folder, and a Steam id would send EA
        // app copies to Steam.
        if *name == "sims4.toml" {
            assert!(
                !startable,
                "the sims 4's executable is outside its user folder; if that changed, \
                 update this test and the pack together"
            );
            continue;
        }
        assert!(
            startable,
            "{name}: the client declares neither a Steam app id nor an executable"
        );
    }
}

// --- instanced play ---------------------------------------------------------
//
// The safety argument for the Play button. An instanced profile puts its mods
// in a directory of its own, so the game install is never modified and there
// is nothing to undo when the game closes — or crashes, or the power goes out.
// These pin the part that makes that true.

#[test]
fn games_that_can_be_instanced_say_so() {
    // Play exists only for these. A game that cannot hand its mods to another
    // directory gets no Play button rather than one that modifies the install.
    for name in ["repo.toml", "valheim.toml", "minecraft.toml"] {
        assert!(
            pack(name).instancing().is_some(),
            "{name} should declare how it can be instanced"
        );
    }
    for name in WOW_PACKS {
        assert!(
            pack(name).instancing().is_none(),
            "{name} reads addons from one fixed place and must not claim otherwise"
        );
    }
}

#[test]
fn only_the_injector_is_allowed_in_the_game_folder() {
    // Everything else belongs to the instance. If this ever widens, an
    // "instanced" profile would start modifying the real install again.
    for name in ["repo.toml", "valheim.toml"] {
        let p = pack(name);

        for injector in [
            "winhttp.dll",
            "doorstop_config.ini",
            "run_bepinex.sh",
            ".doorstop_version",
        ] {
            assert!(
                p.belongs_in_game_dir(std::path::Path::new(injector)),
                "{name}: {injector} has to sit beside the executable"
            );
        }

        for mine in [
            "BepInEx/plugins/SomeMod.dll",
            "BepInEx/config/SomeMod.cfg",
            "BepInEx/core/BepInEx.dll",
            "BepInEx/patchers/Thing.dll",
            "options.txt",
        ] {
            assert!(
                !p.belongs_in_game_dir(std::path::Path::new(mine)),
                "{name}: {mine} belongs to the instance, not the game folder"
            );
        }
    }
}

#[test]
fn minecraft_needs_nothing_in_the_game_folder() {
    // Its launcher takes a gameDir, so the vanilla install is untouched
    // entirely — there is not even an injector to plant.
    let mc = pack("minecraft.toml");
    let rules = mc.instancing().expect("minecraft can be instanced");
    assert!(rules.game_files.is_empty());
    assert!(!mc.belongs_in_game_dir(std::path::Path::new("mods/sodium.jar")));
}

#[test]
fn a_doorstop_pack_names_the_assembly_to_invoke() {
    // BepInEx works out its whole root from where this was loaded from, which
    // is the entire mechanism. Without it there is nothing to point at.
    for name in ["repo.toml", "valheim.toml"] {
        let p = pack(name);
        let rules = p.instancing().expect("declared above");
        assert_eq!(rules.kind, modifile_core::pack::InstanceKind::Doorstop);
        assert_eq!(
            rules.target.as_deref(),
            Some("BepInEx/core/BepInEx.Preloader.dll"),
            "{name}"
        );
    }
}

// --- Team Fortress 2 ------------------------------------------------------

/// Where one archive entry of a TF2 mod lands, given the folder a wrapping
/// rule makes for it; `None` when nothing installs it.
fn tf2_dest(path: &str, folder: &str) -> Option<String> {
    let tf2 = pack("tf2.toml");
    let client = tf2.target("client").unwrap();
    let rule = tf2.rule_for(path, "client")?;
    tf2.destination_in(path, client, rule, folder)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
}

#[test]
fn tf2_mods_land_in_custom_whatever_shape_the_archive_is() {
    // A folder named for the mod, the most common layout.
    assert_eq!(tf2_dest("MyHud/resource/ui/hudplayerhealth.res", "x").as_deref(), Some("tf/custom/MyHud/resource/ui/hudplayerhealth.res"));
    assert_eq!(tf2_dest("MyHud/info.vdf", "x").as_deref(), Some("tf/custom/MyHud/info.vdf"));
    // That folder wrapped in another (a real GameBanana RAR, mod 735329).
    assert_eq!(
        tf2_dest("Demoman To Mad Mew Mew/Pink Demoman/materials/vgui/a.vtf", "x").as_deref(),
        Some("tf/custom/Pink Demoman/materials/vgui/a.vtf")
    );
    // Packed from the game folder, or from the custom folder.
    assert_eq!(tf2_dest("tf/custom/MyHud/info.vdf", "x").as_deref(), Some("tf/custom/MyHud/info.vdf"));
    assert_eq!(tf2_dest("Team Fortress 2/tf/custom/skin.vpk", "x").as_deref(), Some("tf/custom/skin.vpk"));
    assert_eq!(tf2_dest("custom/foo/materials/a.vmt", "x").as_deref(), Some("tf/custom/foo/materials/a.vmt"));
    // A .vpk wherever it is.
    assert_eq!(tf2_dest("pak/thing.vpk", "x").as_deref(), Some("tf/custom/thing.vpk"));
    // Loose contents get a folder of their own, named for the download.
    assert_eq!(tf2_dest("sound/ui/hitsound.wav", "hitsound_v2").as_deref(), Some("tf/custom/hitsound_v2/sound/ui/hitsound.wav"));
    assert_eq!(tf2_dest("info.vdf", "hud_v3").as_deref(), Some("tf/custom/hud_v3/info.vdf"));
    // A map on its own goes to maps; a readme at the top is not installed.
    assert_eq!(tf2_dest("cp_dust2bowl.bsp", "x").as_deref(), Some("tf/maps/cp_dust2bowl.bsp"));
    assert_eq!(tf2_dest("readme.txt", "x"), None);
}

#[test]
fn tf2_knows_its_own_files_and_warns_about_vac() {
    let tf2 = pack("tf2.toml");
    assert!(tf2.is_game_owned("tf/custom/readme.txt"));
    assert!(tf2.is_game_owned("tf/custom/workshop/123/file.vpk"));
    assert!(!tf2.is_game_owned("tf/custom/hitsound/sound/ui/hitsound.wav"));
    assert!(tf2.pack.online.warns());
    assert_eq!(tf2.pack.online.anti_cheat.as_deref(), Some("VAC"));
    assert_eq!(tf2.pack.search.gamebanana_game_id, Some(297));
    // Every flavour of archive GameBanana hosts is unpacked.
    let client = tf2.target("client").unwrap();
    for name in ["hud.zip", "hud.7z", "hud.rar", "skin.vpk"] {
        assert!(tf2.select_asset(&[name.to_string()], client).is_some(), "{name}");
    }
}

// --- The Sims 4 -----------------------------------------------------------

/// Where one archive entry of a Sims 4 mod lands, given the folder a wrapping
/// rule makes for it; `None` when nothing installs it.
fn sims_dest(path: &str, folder: &str) -> Option<String> {
    let sims = pack("sims4.toml");
    let client = sims.target("client").unwrap();
    let rule = sims.rule_for(path, "client")?;
    sims.destination_in(path, client, rule, folder)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
}

/// Folders between `Mods` and the file.
fn depth_in_mods(dest: &str) -> usize {
    let rest = dest.strip_prefix("Mods/").unwrap_or_else(|| panic!("{dest} is not under Mods"));
    rest.matches('/').count()
}

#[test]
fn sims4_script_mods_are_never_more_than_one_folder_deep() {
    // The game ignores a .ts4script deeper than Mods/<folder>/, silently. So
    // whatever shape the archive is, every script must land within that.
    let shapes = [
        "mc_cmd_center.ts4script",
        "MCCC/mc_cmd_center.ts4script",
        "MCCC 2024.9/MCCC/mc_cmd_center.ts4script",
        "a/b/c/d/e/f/g/deep.ts4script",
        "Mods/MCCC/mc_cmd_center.ts4script",
        "Mods/Pack/MCCC/mc_cmd_center.ts4script",
        "The Sims 4/Mods/MCCC/mc_cmd_center.ts4script",
        "Mods/loose.ts4script",
    ];
    for path in shapes {
        let dest = sims_dest(path, "mod_download").unwrap_or_else(|| panic!("{path} not installed"));
        assert!(dest.ends_with(".ts4script"), "{path} -> {dest}");
        assert!(depth_in_mods(&dest) <= 1, "{path} -> {dest} is too deep for the game to load");
    }
}

#[test]
fn sims4_packages_are_never_more_than_five_folders_deep() {
    let shapes = [
        "cc.package",
        "Hair/cc.package",
        "a/b/c/d/e/five.package",
        "a/b/c/d/e/f/six.package",
        "a/b/c/d/e/f/g/h/eight.package",
        "Mods/a/b/c/d/e/five.package",
        "Mods/a/b/c/d/e/f/six.package",
    ];
    for path in shapes {
        let dest = sims_dest(path, "mod_download").unwrap_or_else(|| panic!("{path} not installed"));
        assert!(depth_in_mods(&dest) <= 5, "{path} -> {dest} is too deep for the game to load");
    }
}

#[test]
fn sims4_mods_keep_their_folders_where_the_game_allows() {
    // A mod's own folder, kept as it is, scripts and configs together.
    assert_eq!(sims_dest("MCCC/mc_cmd_center.ts4script", "x").as_deref(), Some("Mods/MCCC/mc_cmd_center.ts4script"));
    assert_eq!(sims_dest("MCCC/mc_settings.cfg", "x").as_deref(), Some("Mods/MCCC/mc_settings.cfg"));
    assert_eq!(sims_dest("MCCC/mc_cmd_center.package", "x").as_deref(), Some("Mods/MCCC/mc_cmd_center.package"));
    assert_eq!(sims_dest("Hair/Long/cc.package", "x").as_deref(), Some("Mods/Hair/Long/cc.package"));
    // Packed as the Mods folder: the extra level goes.
    assert_eq!(sims_dest("Mods/MCCC/mc_cmd_center.ts4script", "x").as_deref(), Some("Mods/MCCC/mc_cmd_center.ts4script"));
    // Loose at the top of the archive, or a bare download: straight into Mods,
    // which is also where a player's own loose CC already is.
    assert_eq!(sims_dest("cc.package", "x").as_deref(), Some("Mods/cc.package"));
    assert_eq!(sims_dest("tool.ts4script", "x").as_deref(), Some("Mods/tool.ts4script"));
    // A script the game could not load is pulled up into a folder named for
    // the download.
    assert_eq!(
        sims_dest("MCCC 2024.9/MCCC/mc_cmd_center.ts4script", "MCCC_2024.9").as_deref(),
        Some("Mods/MCCC_2024.9/mc_cmd_center.ts4script")
    );
}

#[test]
fn sims4_never_installs_into_tray_saves_or_over_the_games_own_files() {
    for path in [
        "Resource.cfg",
        "Mods/Resource.cfg",
        "MyMod/Resource.cfg",
        "Household/0x1234.trayitem",
        "Lot/0x1234.blueprint",
        "Lot/0x1234.bpi",
        "Household/0x1234.hhi",
        "Household/0x1234.sgi",
        "Household/0x1234.householdbinary",
        "Room/0x1234.room",
        "Room/0x1234.rmi",
        "Slot_00000001.save",
        "Saves/Slot_00000001.save.ver0",
        "readme.txt",
        "preview.png",
    ] {
        assert_eq!(sims_dest(path, "x"), None, "{path} must not be installed");
    }

    let sims = pack("sims4.toml");
    assert!(sims.is_game_owned("Mods/Resource.cfg"));
    assert!(!sims.is_game_owned("Mods/MCCC/mc_cmd_center.ts4script"));
    // Only Mods is ever scanned or written.
    let client = sims.target("client").unwrap();
    let root = std::path::Path::new("user");
    let managed: Vec<_> = sims.managed_dirs(client, root).into_iter().map(|(p, _)| p).collect();
    assert_eq!(managed, vec![root.join("Mods")]);
}

#[test]
fn sims4_is_the_user_folder_with_one_shared_mods_folder() {
    let sims = pack("sims4.toml");
    // One Mods folder for every profile: activate and deactivate, like WoW.
    assert!(sims.instancing().is_none());
    assert!(!sims.pack.running.allow_changes);
    assert!(!sims.pack.online.warns(), "the sims 4 has no anti-cheat to warn about");
    assert_eq!(sims.pack.search.curseforge_game_id, Some(78062));

    let client = sims.target("client").unwrap();
    assert!(client.processes.iter().any(|p| p == "TS4_x64.exe"));
    // No Steam hint: it would send an EA app copy's Play to Steam.
    assert!(client.steam.is_none());
    // Found through the real Documents folder first.
    assert!(client.candidates[0].starts_with("${DOCUMENTS}/"));

    // The user folder is recognised by what the game writes there; the
    // install folder, which holds no mods, is not.
    let dir = std::env::temp_dir().join(format!("modifile-sims4-{}", std::process::id()));
    let user = dir.join("The Sims 4");
    let install = dir.join("EA Games").join("The Sims 4");
    std::fs::create_dir_all(user.join("Mods")).unwrap();
    std::fs::create_dir_all(install.join("Game").join("Bin")).unwrap();
    std::fs::write(user.join("Mods").join("Resource.cfg"), b"Priority 500\n").unwrap();
    std::fs::write(install.join("Game").join("Bin").join("TS4_x64.exe"), b"").unwrap();
    assert!(sims.matches_markers(client, &user));
    assert!(!sims.matches_markers(client, &install));
    std::fs::remove_dir_all(&dir).ok();

    // A script mod is code you cannot read; a .package is data.
    assert!(sims.is_executable("mc_cmd_center.ts4script"));
    assert!(!sims.is_executable("cc.package"));
}

#[test]
fn sims4_takes_archives_and_bare_files() {
    let sims = pack("sims4.toml");
    let client = sims.target("client").unwrap();
    for name in ["mod.zip", "mod.7z", "mod.rar", "cc.package", "tool.ts4script"] {
        assert!(sims.select_asset(&[name.to_string()], client).is_some(), "{name}");
    }
    assert!(sims.select_asset(&["setup.exe".to_string()], client).is_none());
    assert!(sims.should_unpack("mod.zip"));
    // A .ts4script is a zip inside, and must go in unopened.
    assert!(!sims.should_unpack("tool.ts4script"));
    assert!(!sims.should_unpack("cc.package"));
}

// --- Cyberpunk 2077 and GUILTY GEAR -STRIVE- -------------------------------

/// Where one archive entry lands in a bundled pack's client target.
fn dest_in(pack_name: &str, path: &str, folder: &str) -> Option<String> {
    let p = pack(pack_name);
    let client = p.target("client").unwrap();
    let rule = p.rule_for(path, "client")?;
    if rule.skip {
        return None;
    }
    p.destination_in(path, client, rule, folder)
        .map(|d| d.to_string_lossy().replace('\\', "/"))
}

#[test]
fn cyberpunk_mods_land_where_the_game_reads_them_whatever_the_wrapping() {
    let cp = |path: &str| dest_in("cyberpunk2077.toml", path, "MyMod");
    // Mirrors the game folder.
    assert_eq!(cp("archive/pc/mod/thing.archive").as_deref(), Some("archive/pc/mod/thing.archive"));
    assert_eq!(cp("bin/x64/plugins/cyber_engine_tweaks/mods/x/init.lua").as_deref(),
        Some("bin/x64/plugins/cyber_engine_tweaks/mods/x/init.lua"));
    assert_eq!(cp("r6/scripts/Mod/a.reds").as_deref(), Some("r6/scripts/Mod/a.reds"));
    assert_eq!(cp("r6/tweaks/Mod/a.yaml").as_deref(), Some("r6/tweaks/Mod/a.yaml"));
    assert_eq!(cp("red4ext/plugins/ArchiveXL/ArchiveXL.dll").as_deref(), Some("red4ext/plugins/ArchiveXL/ArchiveXL.dll"));
    // The same inside a folder of the author's.
    assert_eq!(cp("My Mod v2/archive/pc/mod/thing.archive").as_deref(), Some("archive/pc/mod/thing.archive"));
    // The old patch folder goes to mod.
    assert_eq!(cp("archive/pc/patch/old.archive").as_deref(), Some("archive/pc/mod/old.archive"));
    // REDmod folders.
    assert_eq!(cp("mods/CoolMod/info.json").as_deref(), Some("mods/CoolMod/info.json"));
    // Loose files.
    assert_eq!(cp("thing.archive").as_deref(), Some("archive/pc/mod/thing.archive"));
    assert_eq!(cp("Some Folder/thing.archive.xl").as_deref(), Some("archive/pc/mod/thing.archive.xl"));
    assert_eq!(cp("script.reds").as_deref(), Some("r6/scripts/MyMod/script.reds"));
    // Not game files.
    assert_eq!(cp("fomod/ModuleConfig.xml"), None);
    assert_eq!(cp("readme.txt"), None);
    assert_eq!(cp("preview.png"), None);
}

#[test]
fn strive_paks_go_in_a_folder_of_their_own_in_mods() {
    let gg = |path: &str| dest_in("ggst.toml", path, "SolSkin");
    assert_eq!(gg("Sol_P.pak").as_deref(), Some("RED/Content/Paks/~mods/SolSkin/Sol_P.pak"));
    assert_eq!(gg("Colour 3/Sol_P.sig").as_deref(), Some("RED/Content/Paks/~mods/SolSkin/Sol_P.sig"));
    assert_eq!(gg("RED/Content/Paks/~mods/Sol/Sol_P.pak").as_deref(),
        Some("RED/Content/Paks/~mods/SolSkin/Sol/Sol_P.pak"));
    assert_eq!(gg("Sol_P.utoc").as_deref(), Some("RED/Content/Paks/~mods/SolSkin/Sol_P.utoc"));
    assert_eq!(gg("readme.txt"), None);
    assert_eq!(gg("preview.jpg"), None);
}

#[test]
fn strive_paks_want_a_sig_and_nothing_else_does() {
    let gg = pack("ggst.toml");
    let sig = gg
        .companion_for(std::path::Path::new("RED/Content/Paks/~mods/SolSkin/Sol_P.pak"))
        .expect("a pak in ~mods needs a sig");
    assert_eq!(sig.add, "sig");
    assert!(gg.companion_for(std::path::Path::new("RED/Content/Paks/~mods/SolSkin/Sol_P.sig")).is_none());
    assert!(gg.companion_for(std::path::Path::new("RED/Content/Paks/pakchunk0.pak")).is_none());
}

#[test]
fn nexus_games_say_where_on_nexus_they_are() {
    assert_eq!(pack("cyberpunk2077.toml").pack.search.nexus_game.as_deref(), Some("cyberpunk2077"));
    let gg = pack("ggst.toml");
    assert_eq!(gg.pack.search.nexus_game.as_deref(), Some("guiltygearstrive"));
    assert_eq!(gg.pack.search.gamebanana_game_id, Some(11534));
}
