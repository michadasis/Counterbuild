# Counterbuild

[![CI](https://github.com/michadasis/Counterbuild/actions/workflows/ci.yml/badge.svg)](https://github.com/michadasis/Counterbuild/actions/workflows/ci.yml)

A tiny click-through overlay for League of Legends that reads your live game and tells you what to build next against the enemy team you are actually facing.

- One 3 MB `.exe`, written in Rust. No installer, no Overwolf, no Electron, no runtime to install.
- Under 30 MB of RAM and well under 1% CPU: one poll and a redraw of a few milliseconds a second. In ARAM Mayhem, reading the augment cards adds about 30 ms of work a second. It runs below normal priority in Windows' efficiency mode, so the game gets the CPU first; only the short card reads run at normal priority, since Windows' text recognition stalls for seconds below it while the game is busy.
- Updates itself to the current patch from Riot's Data Dragon.
- Starts from what players actually build on your champion and role (OP.GG stats), then adapts it to your game.

## What it does

Every second it reads the official Live Client Data API that the game serves on `https://127.0.0.1:2999`, then:

1. **Profiles every enemy**: kit traits (healing, shields, crowd control, burst, auto-attack reliance, tankiness), what they have really bought (armor, magic resist, crit, lifesteal, AD vs AP), their level, and how fed they are. Fed enemies weigh more.
2. **Follows OP.GG's build order** for your champion, role and mode (fetched once a day): the core build, then the usual 4th, 5th and 6th item options, so it suggests the item players build *next*, not just a popular one.
3. **Scores every completed item in the current patch** for your champion and build style:
   - stat values come from the shop's own prices (Long Sword, Amplifying Tome, Ruby Crystal, ...)
   - armor and magic resist are weighted by the enemy damage split, tenacity by enemy crowd control, lifesteal goes down when they own anti-heal
   - penetration uses the real damage formula against each enemy's current armor or magic resist, so it knows when lethality beats % penetration and the other way round
   - amplifiers (Rabadon's, crit damage) scale with what you already have
   - counter effects (anti-heal, anti-shield, anti-crit, stasis, spell shield, lifeline, cleanse, max-health damage, shred) count only as much as the enemy team needs them
4. **Shows the top 3 items with the reason for each**, a boots pick if you have none, and **exactly what to buy with the gold you have right now** (the most expensive useful component toward your next item, using what you already own). On Summoner's Rift a jungler is told to start with a pet (the one OP.GG's players pick on the champion) and a support with World Atlas, until they have one.
5. **Builds Kayn for his form**: Rhaast as a bruiser, the Shadow Assassin on lethality. Before he transforms it goes by the enemy team (3 or more melee champions fill Rhaast's orbs), then by the items only one form builds, and in every mode.
6. **Flags urgent cheap counters**, for example Executioner's Calling or Oblivion Orb against heavy healing, Quicksilver Sash against suppression.
7. **Learns your builds**: it remembers which items you finish on each champion, separately for Summoner's Rift, ARAM and URF, and leans toward them over time. You can also pin a core build per champion (see Settings).
8. **Rates ARAM Mayhem augment cards**: while the augment choice is on screen it reads the card titles and marks which to take and which to reroll, using OP.GG's augment tiers and ranking for your champion.
9. **Builds around augments in ARAM Mayhem**: it notes which card you take (the one you click) and adjusts the build to it, for example crit items with Jeweled Gauntlet, on-hit items with Ethereal Weapon, or the item an Upgrade augment upgrades. When you hold Tab it reads the augment icons on the scoreboard and counters the enemies' augments the way it counters their items: anti-heal against healing augments, penetration and max health damage against Goliath or Tank Engine, Frozen Heart or Randuin's against attack speed augments.

## Requirements

- Windows 10 or 11, 64-bit.
- League set to **Borderless** (Settings, Video, Window Mode). No external overlay can draw over exclusive Fullscreen.
- For augment ratings: the game client in English (OP.GG's augment names are English) and English in Windows' languages, which provides Windows' built-in text recognition (Settings, Time & language, Language & region; most PCs already have it). The log says so if it's missing.

## Run

1. Download `Counterbuild.exe` from the [latest release](https://github.com/michadasis/Counterbuild/releases/latest) and run it. Windows SmartScreen may warn because the file is not code-signed: choose *More info*, then *Run anyway*. You can also build it yourself (see below).
2. A tray icon appears. Start a game and the panel appears on the right side of the screen.

| Action | How |
| --- | --- |
| Show or hide | `Ctrl+Shift+B`, or left-click the tray icon |
| Position, size, start with Windows, exit | Right-click the tray icon |
| Put the panel anywhere | Tray menu, *Move overlay...*, then drag it. Enter saves, Esc cancels |
| Settings file | Tray menu, *Edit settings...* |

The panel is click-through and never takes focus, so it cannot get in the way of your clicks (except while you move it). By default it only shows while the game window is focused. Outside a game, *Move overlay...* shows a small stand-in panel to drag. The spot is kept as a share of the game window, so it stays in place at another resolution.

## Reading the panel

- **Header**: your gold, champion, detected build style and level.
- **Enemy damage**: how much of the damage coming at you is physical (red) vs magic (blue), weighted by threat.
- **Enemy icons**: sorted by threat. A gold border and dot mean that enemy is fed. Border color shows their damage type.
- **Build next**: the 3 best items right now with the reasons. The price is what you still have to pay given the components you own, and it turns teal when you can afford it. "OP.GG core (52% WR)" means the item is part of the most-built core build, with its win rate; "OP.GG item 4" means players usually build it as their 4th item. Items from OP.GG's builds always come first; the last line is kept for the best item outside them, marked "off-meta", as an afterthought (often a counter for this game, like anti-heal against heavy healing). "with OP.GG stats" appears next to the title once that data has loaded.
- **Boots**: shown when you have no upgraded boots yet.
- **Buy now / Next component**: what to buy at your next back.
- **Anti-heal now / Cleanse now**: a cheap counter when the enemy team calls for it.
- **Augment pick** (ARAM Mayhem): the augment cards on screen, left to right, with OP.GG's tier for your champion (S, A, B, or below B) and its place in OP.GG's list (`A · #13`). The cards are compared with each other: *Take* is the one highest in OP.GG's list, whatever its tier, so even with three B cards you know which to take. The others say *Reroll*: not this one (reroll it if you have rerolls left; if not, just take the *Take* card). If OP.GG's augment page can't be read, the app falls back to OP.GG's data feed, which only has the tiers below B: cards missing from it say *S to B tier* and *Even*, since it can't tell them apart. *No data* means OP.GG has no data on that augment for your champion. The section appears about a second after the cards and disappears a couple of seconds after you pick. On a very weak PC you can turn it off with *Rate augment cards* in the tray menu.
- **Augments in the reasons** (ARAM Mayhem): *with Eureka* on an item one of your augments makes better, *vs augments: Vladimir (Goliath)* on an item that counters an enemy's augment. Augments that only give stats need nothing extra, since the game already counts them in your stats. If the wrong augment was noted as yours, fix it in the tray menu under *Augments taken this game*. The scoreboard shows only each augment's glyph, and many augments share one (an anvil for item augments, a starburst for damage, a shield for resilience). An icon shared that way reads as all the augments it can be, and counts for their average: a glyph several healing augments share still counts toward anti-heal. Your own augments are told apart by the cards you picked them from.

## Settings

`%LOCALAPPDATA%\Counterbuild\config.json`. Changes are picked up within a few seconds, no restart needed.

| Key | Default | Meaning |
| --- | --- | --- |
| `hotkey` | `Ctrl+Shift+B` | Show/hide key. Needs a modifier unless it is an F-key, for example `F8` |
| `position` | `right` | `right`, `top-right`, `left`, `top-left`, `bottom-left`, or `custom` for a panel dragged into place |
| `customX`, `customY` | `0` | Where a `custom` panel's top left corner is, as a share of the game window (0 to 1) |
| `offsetX`, `offsetY` | `0` | Pixel nudge from the chosen position |
| `scale` | `1` | Size multiplier (the panel already scales with your game resolution) |
| `opacity` | `0.94` | 0.3 to 1 |
| `maxItems` | `3` | How many items to list (1 to 5) |
| `pollMs` | `1000` | How often to read the game, in milliseconds |
| `hideWhenUnfocused` | `true` | Hide when you alt-tab out of the game |
| `core` | `{}` | Items you always want on a champion, ranked first until you own them |
| `metaSource` | `opgg` | Where most-built data comes from: `opgg`, or `off` to use only the built-in logic |
| `metaUrl` | `https://mcp-api.op.gg/mcp` | OP.GG endpoint |
| `augments` | `auto` | Rate augment cards: `auto` in ARAM Mayhem, `always` on any Howling Abyss game, `off` to never read the screen. Also in the tray menu |

Example `core`:

```json
"core": {
  "Ezreal": ["Trinity Force", "Manamune"],
  "Jinx": ["Yun Tal Wildarrows", "Infinity Edge"]
}
```

## Is it allowed?

Counterbuild uses Riot's local Live Client Data API, which exists for third-party tools, Riot's public Data Dragon files, OP.GG's public stats endpoint and, in ARAM Mayhem, OP.GG's augment page for your champion (its robots.txt allows it), and CommunityDragon's copy of the game's augment list and icons (to recognize every augment card by name and the icons on the scoreboard). In ARAM Mayhem it also takes a screenshot of the strip of the game window where the card titles are, every second, and reads the augment card titles with Windows' built-in text recognition, plus two narrow strips where the scoreboard shows the augment icons, and it looks at where the mouse cursor is and whether you click while the cards are up, to note which one you take; the screenshots stay in memory and are never saved or sent anywhere. It does not read game memory, inject anything, press keys, pick augments, or buy items for you. It shows no timers and no information you cannot see in game. It is an ordinary always-on-top window, the same approach other desktop overlays use. Riot's third-party rules prohibit automating decisions and tracking things like enemy ultimate timers; build suggestions are not in that category.

Riot has restricted showing augment statistics during the augment choice in some modes (for example in TFT). Check Riot's current third-party policies if that matters to you, and set `augments` to `off` (or untick *Rate augment cards* in the tray menu) to switch the screen reading off completely.

It is a personal tool, not registered with or endorsed by Riot or OP.GG. Use it at your own discretion.

### What it sends to OP.GG

Only your champion, role and game mode (for example "Ahri, mid, ranked"), once per champion and role per day, plus in ARAM Mayhem a request for OP.GG's public augment page of your champion (for example op.gg/lol/modes/aram-mayhem/lux/augments), once per champion per day; the answers are cached. Nothing from the screen is sent. Nothing about your account, name or match. OP.GG made that endpoint for AI assistants rather than as a documented app API and publishes no terms for it either way, so if they change or close it, the overlay keeps working with its built-in logic. Set `metaSource` to `off` to never contact OP.GG.

## How it decides, and its limits

Your build follows the order players most often build on your champion and role (from OP.GG): with one item done it suggests what they build second, and a usual 5th item waits until you are there. Among OP.GG's options it picks the ones that suit this game, reacting to the game in front of you: who is fed, what they built, how much they heal or shield, how tanky they are, and what you can afford. Items outside OP.GG's builds only get the last line, and urgent cheap counters still show in their own box.

If OP.GG data is unavailable, first and core items come from your champion's class and build style, so for champions with unusual builds, pin a `core` or just play a few games and let it learn. Brand new champions fall back to their class defaults until their traits are added. Arena and Swarm are not supported.

## Files

Everything lives in `%LOCALAPPDATA%\Counterbuild\`:

- `config.json` settings
- `history.json` items you built per champion and kind of game
- `counterbuild.log` errors, if any
- `ddragon\` cached patch data and icons
- `meta\` cached OP.GG builds and augment scores, `augment_names.json` and the augment icons in `augment_icons\`; `opgg_last_response.txt`, `opgg_augments_last_response.txt` and `opgg_tools.json` help debug if no OP.GG data shows up

To uninstall: turn off *Start with Windows* in the tray menu, exit, then delete the `.exe` and that folder.

## Build from source

Rust 1.87 or newer ([rustup.rs](https://rustup.rs)).

```sh
build.bat          # on Windows: builds Counterbuild.exe
./build.sh         # on Linux or macOS: cross-compiles Counterbuild.exe (needs MinGW, see the script)
cargo test         # engine, OP.GG client, renderer and app tests, with real patch data from testdata/
```

Try it without League:

```sh
cargo run --release --example mockgame   # fake game on https://127.0.0.1:2999
# then start Counterbuild.exe, or on Linux or macOS render a preview:
cargo run --release -- --out preview.png
```

## Project layout

| Path | What |
| --- | --- |
| `src/engine/` | Game parsing, enemy profiling, item scoring, buy planning, and the augments that change them (no I/O, no OS code) |
| `src/render/` | Draws the panel into an image with per-pixel alpha |
| `src/app/` | Polling, patch data and icon cache, settings, build history, augment card matching, the augments you take, and the scoreboard icon matcher |
| `src/meta/` | OP.GG builds and augment tiers (a small MCP client, response parsing, daily cache) and the augment names and icons |
| `src/win/` | Layered window, tray icon, hotkey, and screen capture with Windows OCR (WinRT) for the augment cards and the scoreboard |
| `src/main.rs` | Starts the overlay on Windows; a preview tool on other systems |
| `examples/mockgame.rs` | Fake Live Client API for testing |
| `src/render/fonts/` | Go fonts used when Segoe UI is missing (BSD license) |
| `testdata/` | Real patch data and OP.GG answers the tests use |

## License

MIT, see [LICENSE](LICENSE). The Go fonts in `src/render/fonts/` keep their own BSD license, included next to them.

## Legal

Counterbuild isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties. Riot Games, League of Legends and all associated properties are trademarks or registered trademarks of Riot Games, Inc.
