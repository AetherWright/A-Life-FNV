# From simulated roads to a living Mojave

The goal is for a caravan the player meets near Primm to have a history. It came from a real supplier, may already have lost cargo on the road, and can leave a town short of goods if it never arrives. The first build proved that history can advance without loading the towns. The 0.2.0 pilot tests the transition from a wagon to an interactive roadside stop and back.

## What NVForever exposes

Research target is [NVForever v0.10.1](https://github.com/LootJunkieAzza/NVForever/tree/9380034384a0e8ba3191b77e655a24ff7ac1f167). Rust builds a WASI Preview 2 component. We use API 0.3 because it includes world simulation and the earlier gameplay interfaces. Recheck against each release as these interfaces are still evolving.

| Capability | Evidence in the pinned release | Design consequence |
| --- | --- | --- |
| Component ABI and callbacks | [Rust guide](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/docs/codemods/rust-sdk.md), [Rust world-sim fixture](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-codemod/tests/fixtures/rust-sdk-v03-p8/src/lib.rs) | Export `CodeModV03`, register scripts in init and subscribe to gameplay and streaming events. |
| Agent budgets | [Validation and quotas](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-codemod/src/phase3h.rs) | 64 per mod, 256 globally, 32 waypoints per route, 2,048 payload bytes, speed 0–2,000 and at least 128 units between streaming radii. Keep durable population independent of those slots. |
| Travel | [Simulation bridge](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/engine/nvf-play/src/codemod_p3h.rs#L238-L356) | Movement uses frame delta, follows straight lines, cycles waypoints and checks exterior world and 3D distance. World ID zero matches any exterior. Bind to WastelandNV explicitly. |
| Materialization | [Renderer](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/engine/nvforever/src/codemod_world_sim.rs#L65-L345), [Luau demonstration](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/examples/codemods/mojave-alife-caravan/main.luau) | The renderer constructs meshes. The bridge initializes the optional materialized reference to None. Passing an actor form does not establish a usable NPC in this path. |
| Clock, saves and observations | [Gameplay WIT](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/schemas/codemod/wit/world.wit), [calendar](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-sim/src/clock.rs#L195) | GameDaysPassed already includes fractional days. Use one clock. Save logical state under a mod-owned key, never engine handles. |
| Geography | [Observed town cells](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/tools/stress/stress/tour.py#L129-L142), [spatial bridge](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/engine/nvf-play/src/codemod_p2b.rs#L3058) | Cell centers are anchors only. Terrain sampling can fail and a nav query can return an empty path. |
| Actor creation and orders | [Content and AI WIT](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/schemas/codemod/wit-v02/world.wit#L808-L912), [engine spawn path](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/engine/nvf-play/src/codemod_p2c.rs#L1735-L1760) | A separate owned reference can be created with an explicit cell. Creation is deferred. Verify alias mapping and cleanup before depending on combat events. |

## Original strategic model in 0.1.0

The authoritative model lives in Rust. The Wasm adapter supplies the clock, storage and visual agents. Native tests use the same model. If all global slots are taken, the strategic model continues and retries missing agents after ten seconds of gameplay ticks.

- **Map.** Goodsprings, Primm, Mojave Outpost, Nipton, Novac, McCarran Gate, Nellis Approach and Jacobstown. Ten undirected links carry travel times, risk and recent traffic. The shortcuts are hypothetical and do not indicate safe passage through restricted areas.
- **Time.** At most twelve ten-minute steps per callback. Waiting one day takes twelve catch-up callbacks. No discarded elapsed time. Earlier clock values cannot run history backwards. A save load explicitly replaces history. Menus suspend strategic processing.
- **Decisions.** A caravan takes up to six surplus units above a town's reserve of sixteen. Empty parties seek stock, loaded ones seek demand. They avoid risk and congestion. Patrols prioritize danger and raiders prefer busy links. Parties penalize immediate reversals and duplicate assignments. Ties follow table order. Hourly supply, consumption, risk decay and traffic decay are tuning assumptions.
- **Encounters.** Near each other on the same link, a patrol forces a raider to reverse. Otherwise it can take up to three cargo units and increase risk. A six-step cooldown limits repeat attacks. There are no deaths, reinforcements, player interventions or persistent stolen-goods inventories yet.
- **Display.** The guest periodically corrects positions from strategic time. Each engine agent has one waypoint for interpolation so the host cannot cycle a convoy back to its origin. Streaming radii are 4,096 and 5,120 units. Missing terrain uses an approximate height of 8,370. Runtime visibility can be wrong near cliffs or unloaded terrain.
- **Persistence.** Save v1 uses fixed party slots and table indices. Reordering roads, towns or party roles requires migration. The guest validates bounds before use, preserves unknown data and pauses on unsupported state. It checkpoints after advancing to the current clock and before saves. No file access is needed.

The original manifest requests `events` for lifecycle and stream notifications, `game.read` for terrain, `world.sim` for agents, `save` for storage and `script.functions` for the two console queries. The original build has no authority to issue actor orders or edit NPCs.

## Roadside pilot in 0.2.0

The [roadside adapter](../src/guest/roadside.rs) implements part of step 2 below. It keeps long-distance travel abstract and attempts a local stop when a wagon comes within 1,400 units. It checks the engine's exterior world and materialization state, the player's cell grid, local terrain and elevation changes. A test request stages a stationary wagon near the player and waits for the same world check. This release does not validate the full path or nearby obstacles.

### Ownership and actor identity

- The [community NPC list](https://steamcommunity.com/sharedfiles/filedetails/?id=2927663703) gives the traveling merchant base as `0015C4DA` and Crimson Caravan guard as `000ED4D1`. Resolve these IDs from FalloutNV.esm and require NPC_ at runtime. Use a private faction and two owned template clones. Vanilla placed NPCs and their orders stay untouched. Check the inherited outfits and weapons in-game.
- [NVForever's vendor code](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/engine/nvf-play/src/codemod_p2c1.rs#L1348-L1426) writes service flags on the base. Those flags should apply only to the cloned trader. The vendor gets a water target equal to cargo, one to three stimpaks and 150–300 caps, with timed restocking off. These are top-ups. Existing template inventory can exceed the targets.
- World creation returns aliases. Builds through 0.2.1 waited up to twelve update attempts for exactly one loaded actor per owned base in the requested cell. This blocked every interaction when either lookup failed. Version 0.2.2 removes that gate. [Activation](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/engine/nvf-play/src/activate.rs#L1386-L1425) can send the alias to the dialogue callback. Only those two IDs for the current trader can open its barter menu.
- On partial setup failure, release the acquired resources in reverse order. On success, mark that leg used. Departure at the next hub clears the marker. A temporary stop protects only that caravan from off-screen movement and losses. All other groups continue.
- The previous save schema gains an optional visited array with a false default. Persist shipment losses and the used-stop marker, never actor IDs or handle tokens. Trade reconciliation uses the lowest observed trader water count relative to the starting inventory after barter opens. This is an estimate, not an engine receipt. Selling back goods never creates new strategic stock.
- The pair retires beyond 3,000 units, subject to a combat hold out to 8,192, on a multi-step time jump, or on explicit dismissal. A reload resumes abstract travel. No live shop inventory, corpse or guard injuries are reconstructed.

### Verification and live questions

Eight native tests include a one-year strategic soak and old-save migration. The Wasmtime harness tests both ID types, a vanilla bystander, deferred spawning, partial cleanup, missing actors, combat, a death, invalid saves, water purchases and 100 consecutive meetings with no accumulating test handles. The fake host supplies known forms, terrain and inventory. It cannot establish that a particular game installation loads those bases or that barter and AI are functional in play. Follow the [live test](../README.md#test-a-roadside-stop) before extending the encounter radius or allowing multiple simultaneous stops.

## 0.2.1 interaction and defense

The player saw equipment on both actors but no conversation or defense. Normal activation now uses a custom Trade prompt and the owner-scoped CustomActivate callback to queue native barter. A proximity-checked console command bypasses activation. Dialogue remains separately accessible. Hit and death callbacks match both actor aliases and live IDs. Ignore missing sources and attacks from within the pair. Release passive orders and call StartCombat on surviving members against the source. Use a bounded attack order for idle actors and report engine combat flags. This requires game.write. The Wasm smoke test checks both paths, including stale IDs, friendly hits, duplicate attacks and a killing blow. Live validation remains open.

## 0.2.2 orders and services at spawn

The live report of “locating party” followed by a timeout pinned the failure to the old lookup gate. The cause of the missing search results remains unknown. I checked [the current code mod docs](https://github.com/LootJunkieAzza/NVForever/tree/2ff1d58ade0434b1aa3223ede1dd722929f3116a/docs/codemods) and kept the SDK pinned to the tested v0.10.1 release.

- Follow the [quartermaster example](https://github.com/LootJunkieAzza/NVForever/blob/2ff1d58ade0434b1aa3223ede1dd722929f3116a/examples/codemods/bounty-camp/main.luau#L113-L140). Pass each spawn alias directly to AI orders and use the trader alias for the shop, prompt and dialogue. The [bridge](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/engine/nvf-play/src/codemod_p2c.rs#L894-L945) resolves both actor and follow or attack target. The vendor retries stock seeding until the reference exists.
- Use [gameplay reads](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-codemod/src/runtime/gameplay.rs#L327-L384) on observed world IDs. Find each clone separately from load, hit, death, combat and activation events or periodic actor and unfiltered reference searches. Match only private bases. Use the stop location for range while the trader is unobserved and retire the stop if the player leaves that cell. Only subtract sold water if the starting inventory was read before the first barter request.
- Apply a temporary confidence override of 4 to each owned NPC. Leave aggression alone. On an external hit, killing blow or combat start involving a member, release passive orders and issue attack orders to the survivors, including those already in combat. Also request native StartCombat for observed survivors. Release the attack orders after ten checks or when the enemy is gone. Resume guard duties after combat. Clear the confidence layer on cleanup.
- Regression tests hold both NPCs out of spatial results beyond the old timeout, then exercise activation, both console commands, dialogue choices, attack orders, single-member detection, missing inventory, fatal events and cleanup. The 100-stop loop checks that the test host retains no stale confidence layers or encounter handles. A registered shop can still fail to appear if the engine rejects deferred placement. Use `ALife_End` to retire a stranded stop. Live UI and combat remain open checks.

## 0.3.0 supply runs and passing patrols

The live 0.2.2 test confirmed that the menu opened and both NPCs fought. The merchant showed no wares, the corpse still offered Trade, and both NPCs showed as aliases on a second run.

### Where the stock goes

The [vendor bridge](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/engine/nvf-play/src/codemod_p2c1.rs#L1348-L1426) attempts to seed inventory on the physical merchant. The [barter menu](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/engine/nvf-play/src/menu.rs#L488-L517) separately filters rows through [service flags](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-game/src/services.rs#L130-L145). The template lookup can return no static record for a runtime clone, yielding zero services. The NVForever log entries containing “sells” and “holds back” would distinguish filtering from missing items on a live installation.

The [supply ledger](../src/guest/roadside/supplies.rs) keeps shipment water and medical supplies separate from pocket barter. It verifies the cap debit and item gain, attempts a refund on failed delivery and decrements cargo only for successful water purchases. A repeated visit on that leg cannot refill stock. On death, release the activation prompt, dialogue tree and vendor in reverse order and cancel pending requests. Attempt to unpack the remaining stock and receipts once a matching world ID appears. GetCrosshairRef is another candidate source, checked against the two private bases before use. An alias alone cannot receive direct inventory writes.

### Patrols and logistics

The [contract map](../src/map.rs) assigns slots to supply corridors. Each NCR patrol checks the same town inventory that receives shipments. Shortages reduce protection for the current leg and survive save/load. Existing parties complete their current leg and take connected roads to join assigned lanes. Two optional arrays preserve patrol visit and shortage flags in the v1 schema.

Use the [upstream battle fixture](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/tools/stress/stress/battle.py) actor editor IDs with runtime type checks. Clone leaders and escorts separately. Assign NCRFactionNV or VCaesarsLegionFaction to the copies. Faction relations, disguises and crime consequences belong to the host. No placed reference is recruited.

On natural approach or an explicit passage, compute the current leg's unit direction, sample local terrain and use [MoveTo and Follow](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-ai/src/carry.rs#L4798-L4819). Keep encounter and projection mutually exclusive. Trade pauses the leader and resumes the same destination. Combat takes precedence. The host can reject or stall a path, so a bounded lifetime returns the party to strategic simulation. There is still one live pair at a time. The acceptance tests below for continuous navigation, larger groups and multiplayer remain future work.

## 0.4.0 carried inventory and local deliveries

The live 0.3.0 test confirmed direct purchases, loot and walkers. The player observed a long delay between the projection and its walking pair. The earlier arrival check required the party to close from 4,096 to 1,400 units and cross into the player's cell. Now request the projection at 3,200 units, wake the next gameplay tick and accept a 256-unit margin for snapshot motion. [GetExteriorCell](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-game/src/nvse_jip12.rs#L869) can locate a buffered neighbor. Keep both spawns in one cell. Test at road bends, slopes and cell boundaries near Mojave Outpost.

### One shipment

Probe each spawn twice with [FindClosestActor](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-game/src/nvse_sup1.rs#L222) alongside event and spatial lookups. Only a private base match can bind. Put the remainder and earlier payments on the trader once. For each confirmed stack, track changes in total count. Deduct losses up to the remaining cargo, never credit extra stock for deposits. Direct purchases check the debit, physical removal and player receipt. Failed grants attempt restoration and refund. Death unpacks only unconfirmed stacks and pending receipts. Personal and shipment items of the same type are indistinguishable, so losses count against the shipment first. Changes between samples can cancel out.

### A destination earns its stock

The opt-in pilot uses four [merchant identities](../src/guest/shops.rs). Require a matching placed reference and base, a living enabled NPC and a [merchant container](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-game/src/nvse_amata.rs#L225) in the same master. Check the container's base type. Initialize inventory with [GetItemCount](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-game/src/functions/items.rs#L152) before comparing the [read-only count](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-codemod/src/runtime/gameplay.rs#L625). Test Chet first using [NVForever's observed barter example](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/docs/spec-notes/barter-menu.md#L356).

Only positive cargo accepted by the destination creates a delivery opportunity. After catch-up, transfer at most two units per eligible shop, leaving at most eight bottles on its shelf. Subtract the observed gain from the depot. Clear the opportunity even on failure so a player purchase or reload cannot trigger a refill. Compare the log, per-save totals and real barter inventory before expanding to ammunition, medicine or price changes.

## 0.4.1 code-mod API correction

The live test reached both Nash and Cliff but 0.4.0 reported no merchant container. The mock exposed functions from the full game dispatcher. NVForever v0.10.1 limits [code-mod script calls](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-codemod/src/runtime.rs#L2821-L2844) to static gameplay handlers and a [subset of extender modules](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-game/src/functions/codemod.rs#L210-L228). That subset omits the modules implementing GetMerchantContainer, GetExteriorCell, FindClosestActor and GetCrosshairRef. The test double now rejects all four.

- Walk [persistent containers](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-game/src/nvse_refs.rs#L63-L87) in NVVendorChestsCell using GetFirstRefInCell and GetNextRef. Filter to the base master, matching cell, CONT base and a unique candidate by GetOwner or exact vendor editor ID. Chet's [observed stock reference](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/docs/spec-notes/simulation.md#L286) provides an independent lookup. Reject conflicting ownership. Cache matches only for this session and recheck each target at delivery.
- The [barter menu](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/engine/nvf-play/src/menu.rs#L356-L365) can honor scripts that redirect or clear the placed container. This build cannot see that override. Compare a confirmed addition to the visible stock before relying on a particular load order. Delivery attempts skipped in 0.4.0 are never replayed.
- Inspect individual shops with the optional argument to ALife_Deliveries. Compare Nash (1) and Cliff (3) to Chet (0) as a control. The last attempt is per session. The bottle count persists.
- Scan actors in the spawn cell twice at most, use the crosshair-target event and keep the private-base identity check. For adjacent spawns require a loaded static in the target grid square and verify GetParentWorldspace. If unavailable, wait for a closer pass.

## 0.5.0 road navigation

The live 0.4.1 test confirmed a delivery to Nash. Keep strategic arrivals and town stock independent of local path computation. Use two sources of geometry.

1. [Surveys](../src/guest/survey.rs) record player positions in WastelandNV. Filter idle samples, reject discontinuities and validate both endpoints. Canonicalize direction. Each completed polyline has its own save key and [cumulative distances](../src/routes.rs). The projection advances by road fraction in the correct direction. Pass a single short target to the [wrapping world simulator](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/engine/nvf-play/src/codemod_p3h.rs#L263-L291). Keep abstract journey times unchanged.
2. [Local navigation](../src/guest/roadside/navigation.rs) uses a short window from a recorded trail or checks nearby STAT and SCOL road pieces. Object origins only approximate a lane. Prefer forward progress and reject large gaps. The [Goodsprings road example](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/docs/spec-notes/physics.md#L3611) illustrates one naming convention. Without usable geometry, request a path along the travel heading.

Simplify the short section to a 40-unit tolerance before asking the [live path provider](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/engine/nvforever/src/nav.rs#L102-L124) about each leg. Validate endpoints, slopes and detour length. An empty response permits a fallback. An explicit path failure aborts the attempt before spending the encounter. Issue up to 64 targets as a [non-looping patrol](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-ai/src/carry.rs#L4752-L4797) and keep the escort following. When trading or fighting ends, drop passed targets. If a verified leader makes less than 60 units of progress in roughly ten active seconds, try replanning the first remaining segment once. The normal encounter timeout remains in force.

For live verification, compare a staged pass on a corner with the same corner after a survey, then watch the reverse direction without staging. Check disappearing road meshes, bridge height, escort spacing and the transition back to strategic travel. Future work includes joining recorded endpoints across towns, sharing tested routes across saves and following a caravan through multiple consecutive walking windows.

## 0.6.0 split and player caravan plan

The [API 0.3 limits](https://github.com/LootJunkieAzza/NVForever/blob/47c967af3a2ecaa69ffd813249d1d273a83f9a5a/docs/codemods/api-0.3.md#L194-L202) and [v0.10.1 host](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-codemod/src/runtime/v03.rs#L2717-L2742) allow 64 simulation agents per mod and 256 across the game. Three owners could eventually register up to 192 parties if other mods leave enough room. Each agent represents one party. The test roster stays at twelve with one live encounter at a time.

[The core](../src/guest/traffic.rs) discovers exports on the first gameplay tick. [The two helpers](../fragments/worker.rs) depend on the core and publish `traffic_v1`. Each accepts only its own IDs from `alife-fnv`. [Requests](../traffic/src/lib.rs) carry positions, destinations, speeds and labels. The owner looks up and uses its own [world-sim handles](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-codemod/src/runtime/v03.rs#L2833-L2860). The core asks the patrol owner for nearby encounter candidates and retires the selected projection when its actors take over. Raiders remain off-screen. There is one clock, one set of shipment records and one resolution of a raid. Helpers write no save data.

[Interop calls](https://github.com/LootJunkieAzza/NVForever/blob/47c967af3a2ecaa69ffd813249d1d273a83f9a5a/docs/codemods/api-0.3.md#L140-L151) share caller fuel and allow 8,192 bytes per message. Before raising the roster, migrate fixed IDs and save records, split large updates into bounded pages, stagger updates and prioritize parties near the player when slots run low. Test with other mods consuming global slots and measure frame time and combined fuel. Keep the economy stable by scaling shipment demand and raid frequency separately from visible traffic.

### Future dispatch pilot

1. Keep completed `road-v1-*` surveys as shared geometry. Give a player contract its own ID, direction, road sequence, cargo and escort. Pin a route revision at departure so re-recording a bend affects the next trip. Start with Primm–Outpost in both directions.
2. Offer a departure board via [terminal choices](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/schemas/codemod/wit-v02/world.wit#L1044-L1057) or a [menu with an inventory grid](https://github.com/LootJunkieAzza/NVForever/blob/47c967af3a2ecaa69ffd813249d1d273a83f9a5a/docs/codemods/api-0.3.md#L163-L172). Verify stock and payment at confirmation. Persist a single dispatch receipt and test save/load during departure, ambush and settlement before risking player caps.
3. Feed the same shipment through roadside sales, theft and shop delivery. Only credit the player for cargo accounted for at the destination. Test a missed delivery, a return trip and a killed escort.
4. For night identification, test [world and bone light anchors](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/schemas/codemod/wit-v02/world.wit#L115-L155) with dim caravan point lights and patrol spotlights. Check distance culling, real actor references, frame cost and cleanup before enabling lights.

## 0.7.0 local ESM routes

[mojave.py](../tools/mojave.py) reads a single unmodified base master with 24-byte record and group headers, bounded zlib decompression and XXXX subrecord sizes. It follows the WastelandNV world group, including persistent children without a grid coordinate. Named XMRK references provide FULL, TNAM and DATA. Keep raw IDs and names. A marker's icon describes its map appearance and does not assign a faction or economy. Disabled markers stay in the report without generating edges.

[New Vegas navmeshes](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/docs/spec-notes/navmesh.md#L14-L44) have per-mesh vertices, triangle-local neighbors and indexed NVEX links across seams. Several meshes can occupy one cell. Require reciprocal walkable edges, reject deleted, degenerate and water triangles, and skip ledges and conditional portals. In the [upstream survey](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/docs/spec-notes/navmesh.md#L80-L109) only 3,712 of 826,351 triangles across six masters carry the preferred bit. It is a routing preference, with no guarantee that an entire highway is marked.

[Landscape layers](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/docs/spec-notes/world.md#L182-L191) are BTXT and ATXT/VTXT in this format. Match LTEX names and TXST diffuse names heuristically. Sample blended opacity on the quadrant grid at the triangle center. Dijkstra weights 3D center distances by mean traversal cost (preferred 0.45, road paint 0.6, other dry ground 1). A painted cell alone cannot connect disconnected triangles. Cover has no routing weight.

Each enabled marker can anchor to a connected triangle center within 2,048 units. Try the four closest other anchored markers within 30,000 units and a weighted cost ceiling of 40,000. The JSON keeps successful paths. For each existing strategic lane, independently connect matching hub anchors, using cell-center approaches when names or marker positions disagree. Thin the centerline for short walking windows. Reject gaps over 1,250, paths over 1,536 samples and excessive detours. Triangle centers and subsequent thinning can cut corners. Live navmesh checks and manual surveys remain important.

The optional `--road-first` mode weights painted ground at 0.50, dry preferred triangles at 0.85 and ordinary ground at 1.0. This makes a short cut between two stretches of road possible. Reject off-road triangle gradients and connecting grades over 25 degrees. The default tries this policy only on rejected lanes. If needed, try geometric distance on the same slope-filtered network. These choices apply to the ten runtime lanes. Marker discovery retains the original cost model.

On a failed centerline, try a path through shared edge midpoints. Densify long segments within the triangle corridor before thinning. At mismatched seams retain both centers and reject unverified jumps over 1,250. This keeps the Rust validation rules and ALR1 format intact. The report records attempts per road and estimates painted distance by averaging the two endpoints' paint classifications for each center-to-center segment.

The [build script](../build.rs) reserves a fixed data slot loaded via `include_bytes!`. The ALR1 payload stores ten little-endian u16 counts, each followed by that many XYZ float32 triples. Python fills the empty slot in the shipped core or Cargo compiles a local payload from ALIFE_ROADS. The [reader](../src/routes.rs) checks lengths, endpoints, continuity and finite coordinates. Completed walks override baked lanes without copying the bake into saves. Never commit game-derived output.

The optional [Outpost rule](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/crates/fnv-game/walkthrough/find-it-in-your-heart.actions.json) reads vMojave and pauses parties 1 and 6 across travel, encounter selection, map registration, interception and cargo loss. Only the opt-in setting is saved. The stage comes from the host. This is a design choice for the two assignments, including party 6's initial sweep.

For staged patrols only, a nearby projected position plus a confirmed player world can substitute for a delayed online flag after three polls. Ordinary encounters still require a streamed-in agent. The original failed staging attempt lacks a status trace. Check `ALife_Status` for timeout distance and online state, then check module ownership and whether that leg was used.

## 0.8.0 earlier roadside encounters

The road file now wraps ALR1 with ALR2, a little-endian u32 count and up to 8,192 sorted (i16 grid X, i16 grid Y, u32 local CELL) rows. Include only unambiguous WastelandNV grids with navmeshes. Use the index after checking the player's world, a live terrain sample and the resolved CELL type. A nearby static remains the fallback. The [host terrain provider](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/engine/nvf-play/src/codemod_p2b.rs#L1676-L1684) can lack samples for unloaded terrain. Never force a distant cell to load.

The stream-in and stream-out radii are 6,144 and 8,192 units. Keep live walkers out to 7,680 under ordinary conditions. Check stale projections against fractional progress, especially on long roads. Retry failed natural placement on the next poll. Late approaches try to put the leader about 3,400 units upstream. Reject a pair with either position closer than 1,888 units. Extend the path up to 9,400 units to cover the approach and exit. Track the requested starting distance separately from actor discovery and rendering. The live encounter count stays at one.

The first base-master road-first test found nine lanes. Jacobstown–Goodsprings had a 359,010-unit centerline and a 325,062-unit route via shared edges with 81% estimated road paint. A 3.5× distance limit for baked lane 8 admits the latter while rejecting the former. Keep 2.5× for other lanes and all saved walks. Travel schedules are unchanged, so this long route has faster abstract motion. The reported geometry and visible distance still need live verification.

## Implementation sequence

### 1. Make one road believable

Start with Goodsprings–Primm. Record walkable junctions, gate approaches and heights with an opt-in survey tool and the player's local game data. Keep authored coordinates separate from game files. Validate short segments with `spatial_query::find_navmesh_path` when available. Treat an empty path as unknown. Hold the visual at the last valid point or keep the party virtual. Split long legs into windows within the waypoint limit. Compute movement by arc length along each leg.

Accept after walking the route both ways, leaving it during travel, returning by fast travel and testing a changed navmesh. No clipping through buildings, duplicated parties or teleports back to a previous junction.

### 2. Transfer one party to actual actors

The pilot uses `content.define` and `ai.control`. Keep an allowlist of generic, non-quest bases resolved by plugin and local ID. Never take control of a placed quest actor, companion, named merchant or vanilla patrol. Start with one guard and one trader.

1. On approach, validate world, attached cell, terrain and short local path. Allocate a generation number for this party. Suspend abstract theft and delivery for it.
2. Retire its proxy, then call `content::spawn_world_ref` per member with an explicit cell. Store returned aliases and ownership handles in session memory. Creation may finish later or fail. Verify that reads, death notifications and patrol orders refer to the same actors. A failed partial spawn must release every acquired handle.
3. Use `ai_patrols::order_patrol` or `order_move_to` for short segments and `order_follow` for escorts. Let the engine handle combat. Validate any event against the party generation and owned member ID. Keep combatants live while engaged.
4. On exit, reconcile casualties, looting and cargo once. Clear orders, release owned handles through `mod_scope`, then resume the abstract journey at the nearest valid route point. Serialize only logical member IDs and outcomes. A load must invalidate pending callbacks and reconstruct once.

A general encounter spawner is a poor fit for named parties. The [engine loop](https://github.com/LootJunkieAzza/NVForever/blob/v0.10.1/engine/nvf-play/src/codemod_p2c.rs#L1873-L1921) creates replacements in the player's cell and does not return a member list to the caller. If spawned aliases cannot be correlated with actual death and inventory events, document the missing bridge and propose a small upstream change before enabling persistent casualties.

Accept after 100 crossings, a save during combat, a load after one death, an interrupted spawn and a mod disable. Require one representation per party, zero leaked references and no duplicate cargo or rewards.

### 3. Scale beyond engine slots

Give towns, links and parties stable IDs before adding more routes. Maintain a due-event queue for remote departures and arrivals, bucket encounters by road and compare swept intervals. Use a deterministic tie-break and keep a bounded work queue for long sleeps. Start with 256 abstract groups, promote at most 24 nearby or relevant groups and cap live encounters separately. Reserve headroom for other mods. Measure before raising either budget.

Profile in F8 DevTools under sustained travel, fast travel and contested slot limits. Compare with the mod disabled. Track callback cost, queue age, save size, active handles, duplicate sightings and time to settle after one week skipped. A proposed initial target is below 1 ms at the 95th percentile on the test machine during ordinary travel. This is unmeasured.

### 4. Make the Courier matter

Add supply categories, faction-controlled depots, finite reinforcements, wounded survivors and reports that travel with witnesses. Start with a testable consequence. Save the Primm caravan and a later patrol can resupply. Lose it and the patrol diverts to the Outpost, leaving another road exposed. Show the cause through a dated caravan ledger before connecting prices, vendor stock or dialogue. Keep all changes in owned content first. Add opt-in quest and reputation gates only after testing alternate endings and load orders. Co-op requires one authoritative simulation and explicit state replication.

## In-game acceptance tests

Use a disposable save for the revised 0.5.0 encounter and delivery tests in the README and the checks below.

| Scenario | What to check |
| --- | --- |
| Fresh exterior start | Run the status and tracking commands. Verify a nearby proxy appears when approaching its coordinates. Inspect stream messages in the log. |
| Interior and DLC travel | The Mojave simulation advances but its visuals stay out of other worlds and interiors. |
| Wait, sleep, fast travel | No intermediate parade of catch-up positions. Counters advance and the next departure uses the new road conditions. |
| Save A, advance, save B, reload A | Earlier stocks and deliveries return. No extra registrations or contamination between saves. |
| Occupied global slots | Fewer visuals, continued deliveries, then recovery when slots free up. |
| Reload and disable | Check the registry for stale handles, duplicate script functions and orphan meshes. |

The automated tests exercise native simulation and Wasm callbacks with synthetic imports. They do not exercise the live renderer, actual pathfinding, game save serialization or NPC creation.

## 0.9.0 invisible virtual traffic and roster sizes

WorldSim draws every materialized kind, even custom squads; there is no documented render-off flag in v0.10.1. The shipped implementation now keeps coordinate-only virtual projections in each owning module, preserving core authority, the interop boundary and owner fallback. It never registers a world-sim object. Legacy handles are cleared on load. Core evaluates horizontal proximity in WastelandNV at 1.5 × the former 6144-unit streaming threshold, retries safe formation placement and pathing on ordinary polls, and rotates failed candidates to keep engine work bounded. Full actor creation is transactional; leader, guards, orders, confidence and stock are cleaned together if a step fails.

Stable procedural slot sizes range from 2 to 4; caravan capacity is three water units per member, with medical assortment based on actual cargo. Faction patrols use separate private clones and one-use individual kits. Cargo from pre-0.9 saves stays unchanged until the next loading opportunity. Maintain the single local live slot for now, then expand to a capped pool once the engine supports reliable actor identity and streaming lifecycle. Keep the offline graph and hand-recorded routes for eventual player-run trading networks. Next steps: persistent identities and casualties, dynamic graph selection by faction, multi-item manifests, verified barter/merchant container transactions, and unload-aware live group resumption.


## 0.10.0 — Live lifecycle and engine-native movement

- Native Code Mods settings control diagnostic markers, max live parties (1–4, default 3), long native orders, hub dwell, replacement delay and missing-map notification.
- Nine keyed roadside slots share a bounded activation pool; independently bound members, defensive orders, trade dialogue and stock, per-party hold masks. Only one automatic promotion is attempted per tick. Debug WorldSim handles are an optional overlay, never the state source.
- Native target selection follows the recorded/baked line forward toward loaded terrain. The engine decides the intervening path; it may take shortcuts. A natural party stays embodied during a player's pursuit, unloads once at a real destination, sandboxes there, and restocks/departs without replacing the actor. Native failures retry/replan; interior transitions and actual visibility queries remain future work.
- Leader loss disables a party and its cargo until the replacement timestamp; strategic stock funds replacement departures. Ownership and timers save compatibly. Live references are not persisted, nor are individual escort casualties.
- The ESM baker emits an optional bounded AFID role catalog in ALR2. Exact known editor IDs or type-verified base IDs only; validate runtime record type and resolve from the base master. Keep recorded routes, legacy ALR2 and unbaked fallback.

### Next experiments
1. Live-engine validation: measure the first visible distance and last visible retirement, follow a passing caravan through multiple cell boundaries, and walk with it into its destination. Compare native and short-path diagnostics. Test the largest allowed pool and dead patrol replacement.
2. Extend the builder's role catalog with verified leveled NPC/equipment/merchant container metadata and load-order-aware resolution. Make faction roster and hub route selection data-driven from locally generated records. Preserve author-provided/player-recorded routes.
3. Custom transaction UI (research the retained UI capabilities in the pinned SDK): show per-merchant inventory, prices, quantity and cap balance. Validate both sides of each purchase/sale against a persistent goods ledger; reconcile transfers and refuse stale or dead merchant sessions. Keep direct purchases as fallback during testing. Hook accepted delivery/sale events into supply and demand later; avoid rewriting vanilla barter or global prices.
4. Abstract capacity experiment: the shipping build runs without WorldSim registrations, but its present roster, save model and interop messages are still bounded for twelve groups. Expand these together, then stress 64/128/256 virtual parties with quotas disabled and the same small live pool. Measure callback fuel, save size, dispatch fairness and tick time before raising any population setting. Do not interpret removal of WorldSim handles as proof of unlimited simulation scale.


## 0.11.0 — Road Exchange

Implemented a retained-grid layout with two scroll inventories, two proposal lists, quantity controls, explicit balance and confirmation. A modal session is tied to one authenticated live merchant and one panel token; stale panel events cannot reach another caravan. Source data is actual inventory, forms metadata and caps. Compare current stock/price/flags and cap balances before moving goods. The pure Rust exchange engine debits before crediting, verifies final counts and compensates failed changes. A failed compensation locks the encounter's trading and reports the error. Native single-item purchases and vanilla barter (toggle off custom UI) remain available.

The UI is an original, utilitarian two-party bargaining design; no existing game UI art or assets included. Host limitation: drag events are limited to the originating grid, and inventory API exposes counts rather than condition or instance identity. First-pass compatibility policy trades only positive-value stackable Aid, Ammo and Misc items that aren't quest/non-playable/equipped. Same-version baker geometry and catalog are unchanged. Each successful exchange logs per-line forms, quantities, prices and party ID for future economic telemetry. Next: persistent per-caravan goods/cap ledger using load-order-resilient form identity, then per-town demand and delivered/sold accounting. Do not persist transient actor/panel handles.

## 0.12.0 — Offline world atlas and merchant manifests

The baker now stores the bounded AIDX extension after the existing ALR2 lane and optional AFID role catalog. It encodes up to 512 snapped, enabled map-marker nodes with base-master IDs and anchor coordinates, 4,096 proven sparse graph connections, the nearest matched hub by network distance (multi-source Dijkstra, not Euclidean assignment), measured road profiles, and up to 8,192 local ALCH/AMMO/MISC IDs. Unconnected nodes retain an unknown catchment and no invented edges. Old geometry remains usable without AIDX. The guest decodes the extension lazily and exposes inspection via ALife_Atlas. The existing ten lanes and schedules stay in charge; the atlas is not yet a replacement scheduler.

Each caravan's optional manifest holds caps, extra water and up to 256 stable base-master stack counts. Active inventory remains authoritative; checkpoint after exchanges, direct sales, save/retirement, and restore exact eligible counts at next bind instead of seeding. Strategic water travels in the existing shipment ledger. Destroying a leader discards the manifest, including on replacement. A failed restore retires the encounter rather than opening a misleading shop; a failed checkpoint retains the old verified manifest. Base-master resolution must round-trip through the API; do not treat runtime load-order prefixes as persistent identity. Weapons, armor, equipment, DLC/add-on records and quest/non-playable goods are deliberately outside the manifest until instance and plugin identity support is verified. No automatic personal restock or price changes yet.

### Next offline analyses

- Derive terrain/settlement candidates from record evidence: named hubs, placed actors, factions, merchant/vendor references, interior door links and nearby navmesh; keep inferred services and controlling factions distinct from verified data. Store IDs and evidence, not a claim about current quest state.
- Bake feasible candidate jobs (supply lanes, patrol loops, raider bases, safe outdoor loiter/exit points), plus road distances and connectivity at junctions. Keep multiple alternative routes where genuine, so runtime chooses based on current local risk, deadlines and cargo capacity. Do not add paths across disconnected navmesh.
- Derive item definitions and initial stock profiles from eligible records, merchant containers and leveled lists. Separate reproducible static priors from runtime conserved inventory, flows, trade prices and dynamic availability. Add plugin-aware identities when supported.
- Build a compact hub-to-hub routing index and spatial buckets so virtual traffic does not need to traverse the original navmesh at runtime. Future dynamic route selection should operate on the graph, not treat baked risk/ownership as immutable.
- Scale abstract roster only after the save and interop designs can represent dynamic party IDs, then stress the simulation separately from the bounded live projection pool.

Generated world data remains private and installation-specific. No game assets or extracted real-master atlas are included in releases. Test freshly baked data against a real master before making simulation jobs depend on it.

## 0.13.0 — NCR supply detail and offline logistics index

The two NCR supply slots now project five and six distinct actors (4/5 escorts, respectively), compared to three-member NCR patrols. This is physical security, not increased water capacity or a change to virtual encounter resolution. Clones retain native NPC equipment; missing armor/weapon categories can be filled from verified standard NCR forms with personal supplies. Fallback equipment does not reroll while the actor is live.

Military trade is inspired by the surplus goods Ranger Jackson provides in Can You Find It in Your Heart? (see README source). The supply profiles include standard/AP ammunition, food, repair kits, medical goods and restricted military issue. Only verified stackable goods enter the Road Exchange; armor, helmets and rifles stay in physical inventory but are not for sale. Custom-disabled or UI-failure quartermaster interaction is direct dialogue, never the mod's native barter path. The persistent reserve is a separately validated optional map of up to three base-master IDs/counts, including depleted counts. An older NCR ledger receives one supplement without losing goods/caps; the manifest prevents reissue until party replacement. No equipment condition or individual identity persistence, personal stock replenishment or supply demand pricing yet.

The AIDX v2 atlas appends a bounded logistics row per snapped marker: connected-component ID, graph articulation and bridge-end hints, counts of nearby explicitly factioned NCR/Legion actors, known exterior merchant placements, linked exterior doors, and per-hub next hop/distance precomputed with Dijkstra. The runtime validates that a hop follows an actual graph edge and reduces cost exactly. The baker stores evidence ref IDs in the JSON. These are static placement clues, not current faction ownership, verified physical bridge/door access or dynamic routes. The old AIDX v1 and ALR2 geometry remain usable, but users must re-bake to generate these additions. Do not assume absent exterior evidence means no interior settlement. Multiple master/override handling still requires load-order-aware parsing and plugin-aware form identity.


## 0.14.0 — NCR trunk logistics and Ranger assignments

- Preserve original 12 party IDs and ten legacy road IDs; append Ranger slots 12–15 and road IDs 10–20. Exact legacy snapshot array lengths migrate by appending defaults, with no reseed of original parties. The existing three-module ownership and u16 held-party mask cover 16 slots; live group quota is unchanged.
- Use verified legacy trail lengths, painted share, grade, bounded catchment evidence and graph cuts to choose a single reversible Outpost–McCarran corridor; if incomplete, retain old contracts. Both convoys retain a terminal objective until arrival and loiter at each stop. Existing saves join at an actual hub. A fresh game seeds opposite terminals.
- Distribute water by hub reserve demand and surplus. Abstract per-convoy operating funds and per-town accounts settle transactions (buy 6, sell 8); refund failed physical restocking. Accounts are not engine caps, and do not affect player trade funds. Reserve targets use confirmed graph catchment distance, known merchant/door counts as proxies; no inference of current political control or access.
- ARGR v1 follows the existing AIDX trailer, with seven exact named marker IDs and snapped XYZ anchors and eleven separate checked NAVM trajectories. New party slots require a locally verified Ranger NPC base and a valid route. Missing data suspends the slot instead of placing an actor on unverified terrain. Regular Ranger patrols start at Alpha/Charlie/Echo where available; Veteran Ranger squad at Camp Golf has a persistent multi-leg return-to-base condition. Distances determine abstract Ranger leg times. Native live orders retain the existing terrain/streaming and pool bounds.
- Future: actual faction-wide logistics, quest ownership/gates, ammo/food and equipment requisition transactions, radio reports, persistent individual NPC casualties and wounds, cross-component encounters, interior dwell, dynamic prices and personalized plugin override support. Confirm base role IDs, station graph connectivity, real patrol behavior and route timing with a fresh Mojave bake before declaring this playthrough-stable.

## 0.15.0 — Quest-aware corridors and connected station approaches

- Compute two independently verified complete corridors: east via Nipton/Novac and west via Primm/Goodsprings. Gate the western route on original placed ACRE references 000E601E and 000E5CD1, both dead. Read-only objective proxy for the unmarked Claws Out; missing refs fail closed, reward dialogue is not tested. Re-evaluate on load and each strategic time step. Terminal departures choose among permitted routes with deterministic cost/risk/traffic weighting; save the corridor preference, not the quest state. Current legs are never teleported; migrated saves rejoin at junctions.
- Ranger station marker identification is unchanged, but anchor selection now searches nearby actually linked navmesh triangles within bounded horizontal and vertical distances. Label safe walkable components using the same grade/seam restrictions as road-first pathfinding. Pick approaches with shared station links and legacy-hub reachability rather than independent nearest triangles. Bake only routes that pass the usual validation. Report component counts, offsets, and exact remaining failures. The synthetic disconnected-island regression verifies all eleven links without creating any new connection through unwalkable gaps.
- Old ALR1/ALR2/ARGR data and world saves remain readable; a fresh ESM bake is required for corrected stations. No new actor quota, quest writes, or interior access assumptions.

## 0.16.0 — Detached proximity window and commodity manifests

- The shipping core derives current positions from strategic route progress, builds only the nearby candidate window (12,288 horizontal units, 9,216 promotion threshold), and promotes native actors under the same live-group cap. Interior frames do not query distant terrain or publish remote role projections. Explicit staging retains one special candidate. Helpers remain compatibility modules; no production interop projection traffic or WorldSim registration is required. Debug markers and legacy debug builds are opt-in. Role counts distinguish strategic population from nearby candidates and embodied groups.
- Current party IDs, fixed 16-slot roster, ten-minute clock, resource quotas and saved route IDs remain unchanged. A future dynamic population requires scalable party IDs, held sets/position indexing and faction-specific routing; do not simply expand the old bitmask arrays.
- The authoritative bounded depot and shipment maps use semantic commodity keys with verified AFID local form IDs. Water scalar fields are legacy views, migrated/validated with the maps. Old saves seed new depot goods only once, not repeated shipments. Production profiles, per-commodity storage/hold capacities, surplus/demand hints, prices and limited strategic patrol provisions prepare future faction logistics. Actual ownership, capability/strength feedback and dynamic prices remain future work.
- Physical freight is injected once on actor binding; observed decreases consume it, increases become personal stock; merchant checkpoint subtracts remaining shipment stacks so re-materialization cannot double them. Live hub arrival credits only verified removals, failed new loading is refunded; unavailable/failed initial physical binding records loss. Reserved issue stays distinct from trade, and civilian shop delivery remains water-only.
- Native long-run conservation/save checks and synthetic Wasm host tests cover zero WorldSim quota, unreachable helpers, physical multi-good transfers, merchant rebind, and native hub arrival. Fresh local bake is optional if the earlier AFID catalog is present.


## 0.17.0 — multiple master/plugin foundation

Before extending the commodity BTreeMap or building faction warfare, the local
baker now accepts an explicitly ordered sequence of ESM/ESP files. It translates
each plugin's MAST indexes (including NVForever's out-of-range self-index case)
before merging winning definitions. Removed markers, meshes, placements and
items do not survive a deletion override. NAVM intermesh links and LAND/TXST
texture references use the same namespace. Only WastelandNV is navigated in
this release; separate worldspaces are inventoried for later independent maps.

The optional ALP1 plugin table wraps the existing ALR2/AFID/AIDX/ARGR data.
New exterior cell references resolve against their originating plugin name.
Save ABI (party, hub, lane and existing vanilla stock keys) remains unchanged.
The offline item registry includes plugin/local identities and winning source,
so the next inventory migration can use durable keys rather than load indexes.
The runtime checks plugin availability; complete load-order/hash validation
requires a future host API or a fresh local bake.

Next: persist a versioned `(plugin filename, local ID)` commodity key (with
migration of legacy vanilla IDs), classify safe trade goods independently of
faction issue equipment, generate supply and demand per settlement from the
merged atlas, expand from fixed hubs to a dynamic graph, and add faction
territory and reinforcement simulation without using distant WorldSim agents.


## 0.18.0 — regional Mojave and worldspace policy

Move toward a procedural world without changing the existing live party ABI.
Atlas v3 classifies eligible markers, inventories faction sightings and bakes
shortest verified multi-edge regional links. The Rust regional planner
maintains bounded persistent local depots and BTreeMap<Commodity, u16>
manifests, with actual source debits, capacity-limited arrivals, deterministic
consumption/production and supply-funded virtual patrol coverage. Hubs
reference the existing ledger, not duplicate inventories. Stable identities
and retained dormant state allow rebakes; changed geometry or closed gates
hold in-flight goods. The snapshot remains atomic with the original world.
The regional layer does no actor or vanilla-record writes, uses no WorldSim agent slots and
has a six-step catch-up bound. Its local patrols and freight are not yet
embodied. No new vanilla NPCs, faction relations or quest stages are edited.

World policy is based on origin: active WastelandNV, protected Dead Money
and Lonesome Road, candidate Honest Hearts, unmanaged other maps. The baker
records Zion's named local and base-game faction placements without
creating traffic there. Future migration should require a verified
cross-world connection, quest eligibility, source faction surplus, target
capacity and explicitly permitted policy. Do not inject travel into the
protected stories. Old World Blues and mod-added worldspaces stay inactive
until they have independent geometry and rules.

Next: gradually promote regional parties through the existing nearby actor
pool; use durable plugin/local commodity keys for physical trade; then
procedural faction bases, recruitment, real equipment and logistics-limited
influence before combat/territory changes. Validate live quest corridors
and settlements before allowing Zion traffic.


## 0.19.0 — embodied regional duties and stable foreign trade

Atlas v4 extends the validated v3 regional data with a conservative screened
actor candidate list and sampled NAVM polylines for sparse regional edges.
Candidate screening is based on the winning NPC_ record, explicit faction
membership, ordinary role name, no essential/script/template/preset flags,
bounded level, and repeated enabled exterior sightings. This is a conservative
heuristic rather than a comprehensive quest dependency analysis. Uncertain
actor templates and creatures remain virtual or use existing proven fallback
forms. Generic factions without a safe candidate remain abstract.

The regional guest owns one independently allocated temporary formation and
shares the global live group budget. Its duty identity consists of stable
source/destination keys and duty category. A transient hold freezes that
exact abstract record; native movement advances whole strategic steps,
confirmed inventory removal credits the destination, damage/death records
loss, and retirement releases resources. It does not introduce a second
stockpile, spawn WorldSim agents, modify vanilla NPCs, or relocate existing
quest actors. During live binding the freight manifest is carried on the
leader. A failed path/cell/template validation yields no promotion. Native
movement follows loaded targets on the verified polyline. Near a destination
the formation can sandbox while the player remains nearby. Regional trade
interaction is not yet exposed; legacy caravans retain the Road Exchange.

Merchant stock now stores non-base-origin stacks via a durable normalized
FormKey, with original base-master numeric keys retained for backwards
compatibility. Runtime identities round-trip through forms::resolve and
a verified slot cache. The market restores total counts transactionally,
retains a prior manifest on missing/invalid identity and excludes equipment/
quest items. Production/demand and strategic cargo remain classified by the
seven verified commodities, not by arbitrary mod item records.

Future: materialize more simultaneous regional duties only within measured
budget; improve route handoff and procedural role screening based on live
tests; support safe item role classification for dynamic freight and faction
stock. Faction home bases, recruitment, territorial influence and warfare
will need their own carefully bounded module; Zion migration remains later.

## 0.19.1 — budgeted initialization and economic updates

- Preserve v4 atlas and save schemas; reuse existing local bakes.
- Stage decode before publication, replacing temporary tree-based edge
  indexes and path duplicate sets with bounded dense storage and bitsets.
- Share validated immutable road, atlas and regional plan data across saves.
  Load saved road surveys in bounded batches; leave snapshots untouched
  until the complete world is ready.
- Reuse depot and incoming-shipment lookups during hourly search. Separate
  regional catch-up from native actor promotion and snapshot publication.
- Guard the 10M fuel cap with a capacity-scale 85-plugin synthetic bake,
  maximum lane sizes, eight days of catch-up and a cached reload. No new
  simulation population or warfare features in this patch.
