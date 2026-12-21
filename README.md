# A-Life FNV · 0.2.2

A Rust code mod for **NVForever v0.10.1**. Six caravans, three patrols and three raiding parties travel between eight Mojave locations while the Courier is elsewhere. One nearby caravan at a time can stop to trade with you.

[Implementation plan](docs/PLAN.md) · [Roadside encounters](src/guest/roadside.rs) · [Simulation](src/lib.rs) · [NVForever adapter](src/guest.rs) · [Map](src/map.rs)

## Test a roadside stop

1. Use a separate test save. Replace the previous build with the new ZIP in MO2, or put just `codemod.toml` and `mod.wasm` in `codemods/alife-fnv/` under the NVForever home. From a development checkout you can instead launch with `--codemod /absolute/path/to/A-Life-FNV` after building. Use one installation method at a time.
2. Enable **A-Life FNV | Mojave roads**. The `game.write` permission lets the mod request StartCombat on its own two actors in response to a hit or killing blow. Existing permissions include `content.define` for the cloned NPCs, faction and vendor, `ai.control` for their orders and `dialogue.write` for the trader's conversation.
3. Stand on open, level ground outdoors in the Mojave. Check that `ALife_Status` begins with `A-Life 0.2.2`. If a stop has already started, use the party ID it reports. Otherwise run `ALife_Meet 0`, close the console and give it a few seconds. This test command temporarily brings the selected wagon near you even if its simulated journey is far away.
4. Expect a **Road Trader** and **Caravan Escort**. With a full set of engine slots, the count changes from 12/12 to 11/12 proxies because the pair replaces one wagon. Use `ALife_Track 0` to check the cargo before trading. On an existing save, choose another caravan with cargo if necessary.
5. Activate the trader to request native barter directly. If nothing opens, stand close, run `ALife_Trade`, close the console and check `ALife_Status`. Use `ALife_Talk` for the separate road dialogue. Buy two purified waters, close the menu and run the same tracking command. When status shows `cargo tracked` before trading, a six-unit shipment should now have four. Check your inventory, caps and the guard's equipment.
6. Walk away or use `ALife_End`. The pair should retire and the wagon resume. Try loading a save made during the stop. The pair should be gone and the reduced cargo preserved. That caravan gets its next stop after departing the next town.

| Console command | Purpose |
| --- | --- |
| `ALife_Status` | Check build, encounter state, last request, actor visibility, cargo tracking and world totals. |
| `ALife_Track 0` | Inspect one party's route, progress, cargo, local risk and destination supplies. IDs 0–5 are caravans, 6–8 patrols and 9–11 raiders. |
| `ALife_Meet 0` | Stage a test meeting for a caravan, once per leg. If another is active, returns its status. |
| `ALife_Trade` | Request barter with the current live trader within 450 units. |
| `ALife_Talk` | Request the road report dialogue with the same range and combat checks. |
| `ALife_End` | Force cleanup on the next gameplay tick. Avoid using this during combat unless debugging. |

### Reading the result

The previous build reported “locating party” until both NPCs appeared in a single search. That could time out while you were standing in front of them. In 0.2.2, `ready` means the mod has registered the shop, dialogue, prompt and orders. The engine still has to process those requests.

| Status | Meaning |
| --- | --- |
| `alias` | The spawn handle is available. You can try trading and talking immediately. The mod uses the stop position for proximity if it lacks the trader's live ID. |
| `live`, `combat`, `dead` | The mod can read that NPC's state or received a death event. The two actors can have different states. |
| `cargo unverified` | The mod lacks a starting inventory count. Trading can proceed. The mod leaves strategic cargo unchanged by sales during that stop if the first barter request precedes the count. |
| `barter requested`, `dialogue requested` | The host accepted the menu request. Please check whether the menu actually appears. |
| `Meeting timed out` | The wagon never reached the required online state. This is before spawning either actor. Try another open spot outdoors. |

## Defense check

On a disposable save, hit the trader once. After a second check `ALife_Status`. Look for `defense requests 2` if both are alive, then watch whether the escort actually draws and attacks. Reload a save from before the encounter to try hitting the guard first. A request count records commands accepted by the host. The game can flag a fleeing NPC as in combat.

If a step fails, record the full status line immediately after that step, the NVForever version and any A-Life log lines. The log prints spawn handles and any live IDs the game reports.

## Scope

- Natural stops happen near a materialized wagon with suitable local terrain. The trader stays near the stopping point and the escort follows. The strategic journey and abstract raids pause for that caravan only. Route danger and shortages shape the road report.
- Purified water represents the shipment. After barter opens, a decrease in the trader's water can reduce the cargo. Selling items back cannot increase the shipment. Stimpaks, caps and the template's other belongings are local to this temporary shop. **Items you sell may disappear when the stop ends.**
- The trader and escort are temporary copies. The trader's death costs the remaining shipment, but the party may recruit a new pair next leg. There is no permanent NPC roster yet. Patrols and raiders still use markers. Caravans travel as wagons between encounters. Straight-line routes and terrain placement can clip scenery.
- Player testing through 0.2.1 confirmed visible equipment, failed interactions, fleeing and a lookup timeout. The 0.2.2 changes have been tested against simulated imports only. Legacy strategic saves load with no prior stops. Keep a pre-test save for rollback.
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
| 1 | 154 | 33 | 18 |
| 7 | 951 | 222 | 133 |

The day-seven snapshot is 1,185 bytes. The test suite also checks a full year of daily save round trips. In-game runs starting at a different point in the hourly supply cycle can diverge.
