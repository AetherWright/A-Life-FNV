# A-Life FNV · 0.9.0

Three Rust code mods for **NVForever v0.10.1**. Six caravans, three patrols and three raiding parties travel between eight Mojave locations. One caravan or patrol at a time can become a group of two to four NPCs walking along its current route.

[Implementation plan](docs/PLAN.md) · [Roadside encounters](src/guest/roadside.rs) · [Supplies](src/guest/roadside/supplies.rs) · [Shop deliveries](src/guest/shops.rs) · [Simulation](src/lib.rs) · [Map](src/map.rs)

## Test distant approaches

If upgrading from 0.8.0, replace all three modules together using the new template. The ALR2 map format is unchanged: you can reuse your previous `roads.bin` without parsing the ESM again. Old save keys, survey routes, purchases, and delivery settings are unchanged. Existing cargo is not magically increased on upgrade; larger caravans load up to their new capacity on departure.

**No more rendered placeholders.** The shipping build stores party coordinates in memory, with the same modular ownership protocol. It does not register WorldSim caravans or squads, which always have a rendered wagon/capsule in NVForever v0.10.1. It begins checking terrain, the exterior cell, and the walking route at 9,216 units (1.5 × 6,144), with an extended 12,288-unit retention radius. These distances are A-Life thresholds, not changes to the game's streaming settings; unavailable cells or unsafe paths delay spawning. Stand along an actual road to compare the natural start distance with the earlier version.

1. Stand on a long open stretch midway between Primm and Mojave Outpost with a clear view up the highway. Keep a separate save. Use `ALife_Road 1` to check geometry and `ALife_Track 1` to see which way the NCR caravan is heading.
2. On an unused leg with no active encounter, run `ALife_Approach 1`. Return to gameplay for a few seconds. The command tests starts from 8,400 down to 2,400 units along the route. A missing loaded cell or insufficient road behind you may prevent staging. The regular `ALife_Pass` remains a close test.
3. Check `ALife_Status` for `approach start` and a distance. The number measures the leader's requested spawn position relative to the player when the group was created. The renderer can still draw an actor later. Report that number and when the group first became visible.
4. Reload the pre-test save for a natural crossing, or wait for the next leg. Look for `natural start`. Natural encounters share one live slot. A staged test consumes that leg's encounter.

## Procedural party roster

| Group | Actual members | Water shipment capacity |
| --- | ---: | ---: |
| Caravans 0–1 | 2 | 6 |
| Caravans 2–3 | 3 | 9 |
| Caravans 4–5 | 4 | 12 |
| NCR patrols 6–7 | 3 | — |
| Legion patrol 8 | 4 | — |

Sizes derive deterministically from party identity; subsequent legs keep the same roster size. A generated formation uses unique private clones of the resolved faction templates, so guard matching and follow/combat orders work independently. Larger escorts use separate follow distances. A patrol receives one water and one stimpak per member as personal kit on its first observed actor binding. Neither personal supplies nor extra escorts add trade cargo. The trader still owns the water shipment and a small medical assortment. Full barter inventory, faction-based dynamic routes, live raiders, and persistent casualties remain future work.

## Generate routes from FalloutNV.esm

If you already baked with 0.8.0, reuse the result from the same game master:

```sh
python3 mojave.py --reuse-roads road-test/roads.bin --template ALife-FNV-0.9.0.zip --out traffic-test
```

Install the generated local ZIP in `traffic-test`. Otherwise bake from the ESM as below. A mod without any baked lanes logs a warning at save load.

The standard ZIP runs with automatic navigation and saved walks. To customize it, put a clean `ALife-FNV-0.9.0.zip` and [mojave.py](tools/mojave.py) in the same directory. With Python 3.11 or newer, run this there, replacing the path with your own game master.

```sh
python3 mojave.py "/path/to/Data/FalloutNV.esm" --template ALife-FNV-0.9.0.zip
```

This only reads your master. It writes a local graph, a compact road file and **`generated/ALife-FNV-0.9.0-local.zip`**. Install that ZIP instead of the template. No Rust, fnvtool or Python packages are needed for this method. Keep the output local. New runs reuse those output names. A zero-lane run produces no new ZIP. Check the printed filename before installing.

- `ALife_Road 1` should say **baked** if the Primm–Outpost route was found. A **recorded** walk wins over baked data on that save. Missing lanes use **automatic** navigation. Testing a staged pass too far from a baked route also uses automatic navigation.
- Check the generator's `stats` and `Missing lanes` lines. A partial bake is allowed. `generated/mojave.json` lists marker coordinates, anchors, nearby edges, the eight hub matches and results for the ten travel lanes. The runtime consumes the ten lanes. Newly discovered markers are candidates for future settlements and jobs.
- This first version supports the base master alone. It cannot see DLC or mod overrides, quest-enabled obstacles or dynamic roadblocks. Recheck bridges, fences and gates in game. Keep a separate test save.

### Let caravans cut across gentle terrain

Use the updated script with the clean 0.9.0 ZIP. The default keeps passing lanes and retries rejected ones. For example, road 8 is Jacobstown–Goodsprings. Each retry prints the measured reason for rejection and the route it tried. `attempts` in the JSON keeps those details.

To try the new road preference on **all ten** lanes while keeping the first build, run this separately.

```sh
python3 mojave.py "/path/to/Data/FalloutNV.esm" --template ALife-FNV-0.9.0.zip --road-first --out road-test
```

This gives road paint the strongest preference. A caravan can cross gentle dry ground to rejoin a road further along. The generator rejects off-road faces or transitions steeper than 25 degrees in this mode. That can exclude a lane the original mode accepted. Compare the two runs before installing. The estimated paint percentage measures how much of the navmesh path is on triangles whose centers sampled road textures. It cannot measure pavement built from placed objects, player traffic or actual encounter frequency.

## Install and check the split

Replace the earlier build and keep a separate test save. For MO2, install the ZIP with its three folders under `NVForever/CodeMods/`. For manual installation, copy those three folders into the **lowercase** `codemods/` directory in your NVForever home. Each folder should contain one manifest and one Wasm file. Use one installation method.

Enable all three in NVForever and review the permissions. New mods start disabled. Restart the game after changing the set of modules. Load the save, close the console for a couple of seconds and run **`ALife_Modules`**. With no encounter active, expect `Caravans/core 6 virtual | Patrols 3 virtual | Raiders 3 virtual`.

| Folder | Responsibilities | Permissions to check |
| --- | --- | --- |
| `alife-fnv` | Caravans, simulation, saves, roads, commands, live NPCs and deliveries | Adds `interop.call` |
| `alife-patrols` | Owns the three military projections | `events`, `world.sim`, `interop.export` |
| `alife-raiders` | Owns the three off-screen raider projections | `events`, `world.sim`, `interop.export` |

Both helpers require this exact version of the core. If one is missing at load, the core takes its parties and reports “in core”. If an active helper stops responding, the core reports the error and keeps that role assigned to the helper to avoid duplicates. The simulation keeps running. The numbers count successful virtual updates, excluding groups currently walking in person. No WorldSim agent slots are consumed; the existing permission is retained to clean up old projections during migration and for developer regression builds.

**Patrol test.** On an unused leg outdoors, run `ALife_Pass 6` and resume play. Once the soldiers start walking, expect `Patrols 2 virtual`. Use `ALife_End`, resume and check that the count returns to three. Try `ALife_Track 9` for a raiding party. Save and reload, then check a known recording with `ALife_Road 1` if you surveyed Primm–Outpost. Completed roads and shipments use the same save keys as 0.5.0.

## Test quest gates

**Off by default.** After testing patrols, use `ALife_Gates 1` outside an encounter and resume gameplay. This save now ties supply caravan 1 and patrol 6 to Ranger Jackson's *Can You Find It in Your Heart?* The parties pause in place and keep their existing cargo until the road is clear (stage 35) or the reward is collected (40). Stage 66 keeps the route locked. Missing quest data allows traffic. No quest stages are changed.

Use `ALife_Gates` to inspect the stage, `ALife_Track 6` for the patrol and `ALife_Gates 0` to turn off the rule. With both parties locked and no active encounter, expect 5 caravans, 2 patrols and 3 raiders. Changes during an encounter take effect when it ends. NCR parties 3 and 7 stay available as controls.

## Test road navigation

Check `ALife_Status` after returning to gameplay. Roads without a survey or a baked lane use automatic navigation.

**Quick check.** Stand near a bend along the Mojave Outpost–Primm highway. Use `ALife_Track 1` to check the NCR supply caravan's direction, then `ALife_Pass 1`. Resume gameplay. Use `ALife_Status` when the group appears. Watch the leader take the bend, trade partway through and let the escorts catch up. A group can meet you once per leg. For a natural pass, leave the party unstaged.

| Walking status | How the mod chose the path |
| --- | --- |
| `baked+mesh` or `baked` | The local ESM supplied the route. |
| `recorded+mesh` or `recorded` | The road you walked supplies the turns. |
| `road+mesh` or `road` | Nearby road objects suggest a local stretch. Check whether the leader stays on the pavement. |
| `navmesh` | The game found a walkable path in the travel direction. It may cut across open country. |
| `terrain` | The path query returned no points. The mod checked the ground along the approach and requested a direct walk. |

The `+mesh` suffix indicates that the host supplied navigation points. An explicit error, a truncated path or an unsafe detour can prevent the spawn. Check the status line and location if a crossing fails. Automatic road detection is local. A long bend well away from a town-to-town line can miss the natural encounter radius.

### Teach the map a road

For the full Outpost–Primm run, start on the road near either town. Enter **`ALife_Record 1`** and walk or run the route you want the parties to use. Check `ALife_Road 1` along the way. At the other end use **`ALife_Record -1`**, check for “Survey complete” and save the game. Every party using road 1 now shares the recorded geometry in either direction. Active groups keep their current short walk. Travel time, shipments and encounter limits stay the same.

- Start and finish within 7,200 horizontal units of each town's simulation center. Stand on the intended route when starting and finishing. Recorded endpoints on different roads may be separated within a town.
- Use `ALife_Record -2` to cancel. Waiting, fast travel, leaving the Mojave, gaps over 1,250 units or reloading can discard an unfinished recording. Previous completed roads survive. To replace a road, record it again and finish successfully.
- To test a recorded bend use `ALife_Pass 1` near the middle of that road on a fresh leg. A staged pass far from the recording uses automatic navigation. To check actual map travel, stand at the bend without using `ALife_Pass`.
- Use `ALife_Track` with a **party number** to see its current **road number**. The numbers are independent. For example, party 6 can use road 1.

| Road | Endpoints | Road | Endpoints |
| --- | --- | --- | --- |
| 0 | Goodsprings – Primm | 5 | Novac – McCarran Gate |
| 1 | Primm – Mojave Outpost | 6 | McCarran Gate – Nellis Approach |
| 2 | Mojave Outpost – Nipton | 7 | McCarran Gate – Jacobstown |
| 3 | Primm – Nipton | 8 | Jacobstown – Goodsprings |
| 4 | Nipton – Novac | 9 | Goodsprings – McCarran Gate |

## Test a roadside stop

1. Keep a disposable save from before the meeting. Use `ALife_Status` to verify **0.9.0**.
2. Stand outdoors in the Mojave on fairly level open ground. If a party is already present, check its number. Use `ALife_End` and let the game run for a second to clear it. Run `ALife_Meet 0` and close the console to bring in a stationary trader and escort. Each group gets one encounter per road leg. Choose another unused caravan with water if necessary.
3. Activate the trader. **Trade opens dialogue** with purified water for 10 caps and stimpaks for 35. Buy water and compare your inventory, caps and `ALife_Track 0`. With a six-unit shipment, buying one leaves five for the destination. The direct sale should work even when status reports two aliases. An empty shipment can still sell medical supplies.
4. Check `ALife_Status`. **carried** means the trader holds the shipment. **manifest** means the live reference is still unknown. **partial** means at least one stack could not be confirmed. Direct purchases work in all three modes. Try the native barter option separately. The engine may filter the goods. Items you sell to temporary NPCs can disappear when the encounter ends.
5. On a disposable save, kill the trader and loot the body. Check that the purchased water is missing, the escort responds and the custom Trade prompt disappears. The trader has one personal stimpak in addition to shipment stock. Only goods and payments still awaiting transfer are added on death. If the trader is still an alias, aim at the body for a few seconds to help identify it.
6. Reload the pre-meeting save to test another outcome. On a save made during the encounter, the group resumes abstract travel with its reduced cargo. No actor handles, temporary shops or corpses are restored.

## Test shop deliveries

Use a separate save. **Off by default.** Run `ALife_Shops 1` after the simulation starts. The setting is saved. Real deliveries can add purified water to Chet in Goodsprings, Johnson Nash in Primm, Lacey at Mojave Outpost and Cliff Briscoe in Novac. Each shop can receive up to two bottles per arrival, capped at eight on hand. Multiple arrivals during one time skip share that two-bottle allowance per shop. The mod leaves prices and other goods alone.

You can check the lookup **before waiting**. Run `ALife_Deliveries 1` for Nash or `ALife_Deliveries 3` for Cliff. The command identifies the chest without adding goods. A chest ID indicates a candidate. A skip reason or scan count helps diagnose missing or conflicting records. The numbers here are shop slots, independent of party IDs.

1. Check `ALife_Deliveries` and `ALife_Track 1`. On a fresh simulation, party 1 leaves Mojave Outpost for Primm with six water and takes about 100 game minutes. On an existing save, check its current direction.
2. Wait two game hours and return to gameplay for a few seconds. Check `ALife_Deliveries` again. It shows cumulative bottle counts and the most recent attempt. The log lists each attempt. Check the recipient's barter menu when possible.
3. Check the selected shop again with its number. Buy a bottle from the shop, save and reload. The sale alone should never trigger another delivery. Only cargo accepted at the destination makes a shop eligible. A staged pass or walking past a storefront does nothing by itself.
4. `ALife_Shops 0` stops future transfers. Previously added bottles remain. Reload the pre-test save to undo them.

A missing merchant, unverified container, full shelf or failed transfer leaves the goods in the local supply pool. Shop totals measure confirmed container additions. They do not measure what the barter menu displays or what remains after vanilla restocks.

## Test a passing group

Run `ALife_Pass 1` in a clear stretch of terrain, then close the console. A quartermaster and NCR soldier should start on the approach side of your position, walk past and continue in the direction of the destination. Try activating the merchant as they pass and let them resume. Use `ALife_Pass 6` for a patrol or `ALife_Pass 8` for Legion scouts. Faction membership can affect hostility and crime. Keep a separate save.

| Party IDs | Assignment |
| --- | --- |
| 0, 2, 4, 5 | Independent road traders choose suppliers and customers. |
| 1, 3 | NCR supply runs serve Mojave Outpost–Primm and McCarran Gate–Novac respectively. |
| 6, 7 | NCR patrols cover those corridors. Party 6 starts with an Outpost–Nipton sweep. |
| 8 | Legion patrol between Nipton and Novac. |
| 9–11 | Raiders operate off-screen with map projections only. |

NCR patrols draw one supply unit at departure. An empty town leaves its departing patrol unable to reduce risk or repel abstract raids that leg. The soldiers can still fight in person. Existing saves rejoin assigned roads via connected towns. The routes are experimental gameplay assignments.

| Console command | Purpose |
| --- | --- |
| `ALife_Gates` | Inspect the Outpost quest rule. Use 1 to enable or 0 to disable. |
| `ALife_Modules` | Check world-sim ownership, active counts and errors. |
| `ALife_Status` | Show version, party, mode, last request, actor states, available supplies and world totals. |
| `ALife_Track 0` | Check route, progress, cargo, local danger and destination stock for IDs 0–11. |
| `ALife_Road 1` | Check road, stored distance and recording progress. |
| `ALife_Record 1` | Start recording road 1. Use -1 to finish or -2 to cancel. |
| `ALife_Meet 0` | Stage a stationary caravan, IDs 0–5. |
| `ALife_Approach 1` | Test a distant approach on the party's current road, IDs 0–8. |
| `ALife_Pass 6` | Stage a passing caravan or patrol, IDs 0–8. |
| `ALife_Talk` | Request the trader dialogue. |
| `ALife_Buy 0` | Buy one water directly. Use `ALife_Buy 1` for one stimpak. |
| `ALife_Trade` | Request the engine's native barter screen. |
| `ALife_Shops 1` | Enable local water deliveries for this save. Use 0 to disable. |
| `ALife_Deliveries` | Check the setting, bottles delivered to each shop and last attempt this session. |
| `ALife_Deliveries 1` | Inspect a shop. Use 0 for Chet, 1 for Nash, 2 for Lacey and 3 for Cliff. |
| `ALife_End` | Retire the current encounter on the next gameplay tick. |

A moving alias may have left its original coordinates. Use the interaction key first to stop it. Console purchases check range against the last known position. A queued meeting needs gameplay ticks outside the menu. If a test fails, capture the full status line, NVForever version, location and relevant A-Life log lines.

## Limits of this build

- A player confirmed purchases, movement, loot and natural encounters in 0.3.0 and a delivery to Nash in 0.4.1. Other vendor associations depend on the load order. The 0.9.0 module and pathing tests use synthetic host data. Real navmesh, road object placement, bridges and NPC behavior still need a live test.
- On roads without a survey or bake, map travel uses straight lines. A-Life attempts NPC placement at 9,216 units. Natural groups need safe ground, an available cell and enough approach distance. No placeholder is drawn while waiting. Late arrivals try to start upstream. The encounter can be skipped if no suitable approach is available. Actual visibility depends on the engine, terrain and settings.
- Water is strategic cargo. Stimpaks and caps belong to the encounter. A fall in carried water reduces the shipment, including losses to theft or native barter. Depositing extra goods never increases the shipment. A dead trader delivers nothing.
- Natural crossings and distant tests have about 240 seconds of walking checks. Close tests have about 75 seconds. Interaction pauses movement for about 12 seconds. Corpses retire after roughly two minutes outside combat, on departure, time jumps or dismissal. A killed trader loses the shipment. Survivor injuries and deaths are not permanent across legs.
- Single-player NVForever only. No game assets are included. The original FalloutNV executable and xNVSE cannot load this component.

## Build and verify

Use recent stable Rust via rustup, Git and the [v0.10.1 release](https://github.com/LootJunkieAzza/NVForever/releases/tag/v0.10.1) of fnvtool on PATH. The SDK dependency is pinned to that release's commit. Cargo may fetch a large Git history on first use.

```sh
rustup target add wasm32-wasip2
cargo test --workspace --locked
cargo run --locked --example mojave
python -m unittest tests.test_mojave
python tools/package.py
```

On Linux, set `NVFOREVER_DATA` to the game's Data folder for the optional game-file comparison. The packaging script requires Python 3.11+, builds and checks the three modules and their load order, then writes a verified six-file ZIP to the parent directory. The generated Wasm and ZIP are build outputs.

For a source build with embedded lanes, run `python tools/mojave.py "/path/to/Data/FalloutNV.esm" --package`. Omitting both package options creates just the JSON and binary. The default build never picks up a previous bake implicitly.

For an optional integration test of the compiled component, run the following in a Python virtual environment from this directory.

```sh
python -m pip install wasmtime==51.0.0
python tests/guest.py --quiet
python tests/guest.py --quiet --split
```

The first run tests the standalone core. The second runs all three Wasm components in separate stores with synthetic NVForever imports and checks ownership, patrol handoff, interrupted calls and fallback. The rejected setup messages are intentional. These tests assert zero registered proxies, a natural handoff at 8,200 units, four-member combat and cargo accounting, and patrol kit allocation. To run the older WorldSim/alias/quest/survey regression suite, compile all packages with `cargo build --workspace --release --target wasm32-wasip2 --features debug-proxies`, copy the three resulting components into the corresponding mod.wasm paths in a temporary test directory, then run the guest harness there without `--quiet`. That feature deliberately reproduces legacy proxy rendering and two-member groups; never distribute those components. It exercises the actual Wasm exports and console functions, but cannot check visuals, engine scheduling or real save files.

## Baseline

From a fresh simulation at day zero, the deterministic seven-day run gives these cumulative counts. Cargo is measured in abstract units. Repelled counts patrol interventions.

| Day | Delivered | Stolen | Repelled |
| ---: | ---: | ---: | ---: |
| 1 | 232 | 41 | 22 |
| 7 | 1326 | 232 | 157 |

The day-seven simulation snapshot is 1,299 bytes. Each completed survey adds a separate save key of up to 18,432 bytes. The test suite also checks a full year of daily save round trips. In-game runs starting at a different point in the hourly supply cycle can diverge.
