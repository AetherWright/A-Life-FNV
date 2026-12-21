# A-Life FNV · 0.5.0

A Rust code mod for **NVForever v0.10.1**. Six caravans, three patrols and three raiding parties travel between eight Mojave locations. One caravan or patrol at a time can become a pair of NPCs walking along its current route.

[Implementation plan](docs/PLAN.md) · [Roadside encounters](src/guest/roadside.rs) · [Supplies](src/guest/roadside/supplies.rs) · [Shop deliveries](src/guest/shops.rs) · [Simulation](src/lib.rs) · [Map](src/map.rs)

## Test road navigation

Replace the previous version with 0.5.0 and restart NVForever. Use one copy on a separate save. Check `ALife_Status` after returning to gameplay. Old saves start with automatic navigation on all ten roads.

**Quick check.** Stand near a bend along the Mojave Outpost–Primm highway. Use `ALife_Track 1` to check the NCR supply caravan's direction, then `ALife_Pass 1`. Resume gameplay. Use `ALife_Status` when the pair appears. Watch the leader take the bend, trade partway through and let the escort catch up. A group can meet you once per leg. For a natural pass, leave the party unstaged.

| Walking status | How the mod chose the path |
| --- | --- |
| `recorded+mesh` or `recorded` | The road you walked supplies the turns. |
| `road+mesh` or `road` | Nearby road objects suggest a local stretch. Check whether the leader stays on the pavement. |
| `navmesh` | The game found a walkable path in the travel direction. It may cut across open country. |
| `terrain` | The path query returned no points. The mod checked the ground along the approach and requested a direct walk. |

The `+mesh` suffix indicates that the host supplied navigation points. An explicit error, a truncated path or an unsafe detour can prevent the spawn. Check the status line and location if a crossing fails. Automatic road detection is local. A long bend well away from a town-to-town line can miss the natural encounter radius.

### Teach the map a road

For the full Outpost–Primm run, start on the road near either town. Enter **`ALife_Record 1`** and walk or run the route you want the parties to use. Check `ALife_Road 1` along the way. At the other end use **`ALife_Record -1`**, check for “Survey complete” and save the game. Every party using road 1 now shares the recorded geometry in either direction. Active pairs keep their current short walk. Travel time, shipments and encounter limits stay the same.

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

1. Keep a disposable save from before the meeting. Replace the previous build with the new ZIP in MO2, or put just `codemod.toml` and `mod.wasm` in `codemods/alife-fnv/` under the NVForever home. Enable one copy and restart. Use `ALife_Status` to verify **0.5.0**.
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
| `ALife_Status` | Show version, party, mode, last request, actor states, available supplies and world totals. |
| `ALife_Track 0` | Check route, progress, cargo, local danger and destination stock for IDs 0–11. |
| `ALife_Road 1` | Check road, stored distance and recording progress. |
| `ALife_Record 1` | Start recording road 1. Use -1 to finish or -2 to cancel. |
| `ALife_Meet 0` | Stage a stationary caravan, IDs 0–5. |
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

- A player confirmed purchases, movement, loot and natural encounters in 0.3.0 and a delivery to Nash in 0.4.1. Other vendor associations depend on the load order. The 0.5.0 pathing tests use synthetic host data. Real navmesh, road object placement, bridges and NPC behavior still need a live test.
- Unrecorded journeys use straight lines between cell centers outside encounters. Natural encounters now check for walkers on the next gameplay frame after streaming in at 3,200 units. The old walking cutoff was 1,400. A loaded neighboring cell can host the pair when a nearby static object identifies the correct grid square and world. Terrain, active combat, other encounters and cell availability can delay a swap. Local movement still depends on engine pathfinding.
- Water is strategic cargo. Stimpaks and caps belong to the encounter. A fall in carried water reduces the shipment, including losses to theft or native barter. Depositing extra goods never increases the shipment. A dead trader delivers nothing.
- A passage lasts up to roughly 75 seconds of active walking checks. Interaction pauses movement for about 12 seconds. Corpses retire after roughly two minutes outside combat, on departure, time jumps or dismissal. A killed trader loses the shipment. Survivor injuries and deaths are not permanent across legs.
- Single-player NVForever only. No game assets are included. The original FalloutNV executable and xNVSE cannot load this component.

## Build and verify

Use recent stable Rust via rustup, Git and the [v0.10.1 release](https://github.com/LootJunkieAzza/NVForever/releases/tag/v0.10.1) of fnvtool on PATH. The SDK dependency is pinned to that release's commit. Cargo may fetch a large Git history on first use.

```sh
rustup target add wasm32-wasip2
cargo test --locked
cargo run --locked --example mojave
fnvtool codemod build .
fnvtool codemod check .
fnvtool codemod package . --out ../alife-fnv.zip
```

On Linux, set `NVFOREVER_DATA` to the game's Data folder for the optional game-file comparison. The archive should have exactly two entries under `NVForever/CodeMods/alife-fnv/`. The generated Wasm and ZIP are build outputs.

For an optional integration test of the compiled component, run the following in a Python virtual environment from this directory.

```sh
python -m pip install wasmtime==51.0.0
python tests/guest.py
```

This test supplies synthetic NVForever imports. The quota, invalid-save, timeout and rejected setup messages are intentional. It exercises the actual Wasm exports and console functions, but cannot check visuals, engine scheduling or real save files.

## Baseline

From a fresh simulation at day zero, the deterministic seven-day run gives these cumulative counts. Cargo is measured in abstract units. Repelled counts patrol interventions.

| Day | Delivered | Stolen | Repelled |
| ---: | ---: | ---: | ---: |
| 1 | 141 | 27 | 15 |
| 7 | 862 | 264 | 121 |

The day-seven simulation snapshot is 1,302 bytes. Each completed survey adds a separate save key of up to 18,432 bytes. The test suite also checks a full year of daily save round trips. In-game runs starting at a different point in the hourly supply cycle can diverge.
