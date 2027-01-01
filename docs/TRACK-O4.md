# Track O4 — narrow the remaining decision writes

**Status:** O22–O24 merged into `main` in
[#617](https://github.com/diegoami/borg-rs/pull/617).
[Milestone 20](https://github.com/diegoami/borg-rs/milestone/20) is closed.
These steps follow O21 in [Track O3](TRACK-O3.md). Step O4 in
[the original Track O plan](TRACK-O.md#steps) covers loadout views.

The proposal started from `main` at `f62c149689ad93b575c00ab2ac4642910d6a359e`
([#603](https://github.com/diegoami/borg-rs/pull/603)). The starting
ratchet counts were 340 `fn_mut_state` and 339 `fn_ref_state` after named
exceptions. At promotion they were 332 and 346. The
[generated inventory](track-o/mut-functions.md) went from 441 to 433
functions taking `&mut BorgState`. Decisions and their callees accounted
for 247 of the starting functions and 239 at promotion.

## Closeout

| Batch | Merged review | Result |
| --- | --- | --- |
| O22 | [#607](https://github.com/diegoami/borg-rs/pull/607) | Restock and preparedness evaluate borrowed inputs and publish readiness and reasons at the existing call boundaries. |
| O23 | [#611](https://github.com/diegoami/borg-rs/pull/611) | Selected checks record stair requests. The check runner applies the records before the next check, and callers keep immediate flow commits when a fallback reads their results. |
| O24 | [#614](https://github.com/diegoami/borg-rs/pull/614) | Trial power scans the trial loadout, then publishes readiness and formatted reasons. Tests pin the inclusive depth limit and exact score bonus. |

The promotion follow-up tests pin restock refusal ahead of a matching
depth refusal and the power-dive guard's use of the leave-level check's
up-stair request. All 16 jobs in the
[integration gate](https://github.com/diegoami/borg-rs/actions/runs/51870067735)
passed at `f8a78ad00117fee5be15420e943a8ee6c0dc6e8e`, including the vanilla
and patched negative controls. The merge commit
`7cc70526f7b5f26bfa38820e71097d0cbf91d9d4` has the same tree as that candidate.

## Original review plan

| Batch | Scope | What the review should establish |
| --- | --- | --- |
| **O22 — Preparedness and restocking** | Start with `borg_restock_as` and its wrapper. Then narrow `borg_prepared_as` and its reason adapters where they share the same state dependencies. Use the existing `Me`, `Kit`, and `Reason` boundaries. Keep readiness updates, home refresh, and reason-buffer writes visible to their callers at the same points. | Static and dynamic branches give the same answer and reason bytes. `ready_morgoth`, home counts, and repeated formatted-reason calls have the same effects and ordering. |
| **O23 — Caution and level transitions** | Use the O22 interfaces in selected caution, leave-level, and stair checks. Group conversions that share the same readiness, goal, or flow dependency. Use the existing `Change` and `Record` paths where the check can defer the write. | Pin the order of readiness reads, flow attempts, fallback decisions, and messages. Keep immediate commits where a later attempt reads the committed map or goal. Cover both accepted and refused movement and the checks that fall through. |
| **O24 — Decisions that refresh or trial a loadout** | Audit the remaining decision-time calls to notice, power, and inventory or store trials. Convert callers that can use an existing `Kit`, `Trials`, or scoring view with the same inputs and write-back timing. Record why a caller retains mutable access when its later steps depend on live writes. | Compare candidate scores, chosen actions, inventory and trait restoration, and bookkeeping order. Preserve the existing donor behavior around store restore defects and keep the behavior-changing [#465](https://github.com/diegoami/borg-rs/pull/465) outside this proposal. |

**Start with restock.** It isolates the first readiness write before the
broader preparedness path reaches home inventory and formatted reasons. Put
the characterization tests first in the O22 review, then narrow the
implementation in separate commits. Compare a static refusal, a dynamic
formula refusal, and a successful restock check. Extend the fixtures for
preparedness to pin repeated formatted calls and the patched and vanilla
callers' different handling of the shared reason buffer. The leave-level
caller in `borg_think_dungeon_util.rs` exercises both forms.

Aim for one review PR per batch, organized into commits for characterization,
conversion, and any caller changes. Split a batch if a second independent
state dependency makes the parity evidence hard to isolate. Treat 247 as the
inventory to triage, with the milestone scoped to the conversions these
batches can demonstrate. Record the dependencies that still require mutation
at closeout.

## O24 loadout boundary

The depth scan uses the trial's loadout and home counts, carrying readiness
between queries. The power adapter publishes the resulting readiness and any
formatted refusal to the live state before it returns the score. The live
power entry also installs its refreshed home counts. Trial callers keep
their home counts in the kit until their existing restoring notice or
write-back.

The store loops still need live write access for notice side effects and
for the restoring notice that updates the inventory marks and traits.
For example, the sale hold can refresh the traits that later guards read
in the same check. Keep those calls and their write-back in place.

## Donor parity and acceptance

- Keep the Track O3 frozen donor at
  `efb6a2d0c8d7839aada9dac740f1ae3fb820bae5`. Record that SHA and the exact
  candidate SHA in each review. Preserve keys, message bytes and order,
  state, saves, RNG draws, and the ordering of effectful engine calls.
- Use `feature/track-o4` from the plan merge on `main` at `ea0c069c`
  and `task/track-o4-*` branches. Both run the Track O workflow, including
  its base comparison and merged-tree checks, before the first code batch.
  Verify that the gate runs on task pushes and PRs into the integration
  branch. The promotion PR into `main` skips the frozen-donor play matrix.
- Run the full existing vanilla and patched parity matrix, including the
  negative controls, on each batch head. For rewritten paths, cite the lane
  and evidence that it reaches the path. Add focused engine-free
  differential or characterization tests wherever lane reach is missing.
- Run the Track O ratchet, generated-inventory checks, read diagnostics,
  and engine-free suites. Report the before and after counts and explain any
  named exceptions. Apply the existing `fn_ref_state` trade only against
  reductions in `fn_mut_state`.
- At closeout, run the full gate on the exact integration head and verify
  the merged tree against `main`. Bundle the accepted batches into one
  promotion PR with the receipts, parity reach, ratchet deltas, and remaining
  mutable boundaries. The owner chooses the reviewer and approves the merge
  into `main`.

## Sale-hold follow-up

Start with the sale hold shared by the leave-level, power-dive, and down-stair
checks. [`legacy_sale_hold`](../borg-rs/src/borg_trip.rs) checks the depth,
character level, and gold before calling
[`borg_count_sell`](../borg-rs/src/borg_store_sell.rs). The count removes
items in trials, recomputes notice and power, and restores live records.
For example, the down-stair path reads light after the sale hold returns.
The inventory loop also has a vanilla early return for a valuable unidentified
item without another copy.

[#620](https://github.com/diegoami/borg-rs/pull/620) characterized the skipped
gate, completed count, and vanilla early return. Its down-stair fixtures
also pin how refreshed light affects the next guard.
[#622](https://github.com/diegoami/borg-rs/pull/622) moved per-slot eligibility
into a function that borrows the current trial view. Each slot still sees
the preceding trial's notice writes and traits. The loop retains the
quantity changes, notice and power evaluation, and live write-back.
The filter test pins the price boundary and vanilla's early zero return
when an unidentified singleton also matches the needed-item filter.

[#629](https://github.com/diegoami/borg-rs/pull/629) isolated the price
threshold computed from the initial trial view. Its tests cover the level
brackets, the depth-50 threshold, gold division, and the clamp.
[#631](https://github.com/diegoami/borg-rs/pull/631) pins the power-loss
margin with the actual sell trial. A loss of 49 or 50 points counts the
stack as sellable. A loss of 51 does not. The test also checks the pack
slots, live traits, and recomputed power after the restoring notice.

[#638](https://github.com/diegoami/borg-rs/pull/638) covers the depth 0/1
and character level 24/25 boundaries. The live potion trait distinguishes
a skipped count from a completed count of 12, even though neither holds
the Borg back. Caution uses the shared gate after checking for an up stair.

[#639](https://github.com/diegoami/borg-rs/pull/639) pins caution's stair
ordering. With no known up stair the count is skipped. With an up stair,
12 sellable stacks refresh the potion trait and allow descent, while 13
block descent. A scary monster allows descent after the 13-stack count
has refreshed the trait.

[#642](https://github.com/diegoami/borg-rs/pull/642) pins the patched guard
for an inherited descent request. No known up stair or low food skips the
sale count. With adequate food, 12 sellable stacks refresh the potion
trait and allow descent, while 13 refresh it and cancel the request.
Vanilla allows descent in all four cases.

[#644](https://github.com/diegoami/borg-rs/pull/644) uses an unequipped
light slot and 12 sellable
stacks. The patched count refreshes the potion trait, then the light
check cancels descent. Vanilla descends without refreshing the trait.

[#647](https://github.com/diegoami/borg-rs/pull/647) covers the town and
fleeing bypasses of the patched guard. In town the Borg descends with an empty light slot. While fleeing,
the first stair decision refreshes the pack and exposes a low food supply,
and the later dive guard leaves the descent request intact.

[#649](https://github.com/diegoami/borg-rs/pull/649) covers the inclusive
avoidance threshold. At
equal danger and avoidance, a preparedness refusal cancels descent
before the sale count. With no refusal, the count refreshes the pack
and allows descent. Above avoidance, the guard leaves descent intact.
Vanilla descends in all three cases.

[#651](https://github.com/diegoami/borg-rs/pull/651) covers brave descent
in both commit modes. Bravery bypasses preparedness and low food. The sale hold, loss
of light after a sale count, and pending recall still block descent.

[#653](https://github.com/diegoami/borg-rs/pull/653) pins the sale count's
position in the down-stair flow. A missing stair skips the count. With both
stairs known, the count refreshes the potion trait and recall state.
Live pending recall blocks movement, and clearing a stale recall lets
the flow proceed.

[#654](https://github.com/diegoami/borg-rs/pull/654) covers the down-stair
flee timer and the inherited stair request. In the patched build, a move toward a down stair four turns ago
still allows descent even when low food cancels the request. At five
turns the exception expires. The cancellation applies to the next check
in both patched cases. Vanilla follows the inherited request.

[#658](https://github.com/diegoami/borg-rs/pull/658) covers ascent. A
recent up-stair flee timer permits climbing in the patched build. Vanilla climbs on an inherited ascent request. Force descent
blocks both routes.

[#659](https://github.com/diegoami/borg-rs/pull/659) covers both stair
directions in both builds. A
remembered stair at the Borg's position emits the standing note. The Borg
executes an inherited stair request only when the current grid has the
matching stair terrain.

[#663](https://github.com/diegoami/borg-rs/pull/663) removes the standing-stair
flags. The patched C donor initializes them to false and assigns false
when a remembered stair matches. The vanilla C donor does the same.
Caution still emits the glyph and stair messages and uses the grid's terrain
directly for movement. Danger alone does not initiate a stair request through
the former standing-stair condition. [Patched declarations](https://github.com/diegoami/borg-rs/blob/2505941e18a5b1fe0079eb5567d1682ac78f8000/angband/src/borg/borg-caution.c#L841-L842), [patched assignments](https://github.com/diegoami/borg-rs/blob/2505941e18a5b1fe0079eb5567d1682ac78f8000/angband/src/borg/borg-caution.c#L1012-L1034), [vanilla declarations](https://github.com/diegoami/borg-rs/blob/efb6a2d0c8d7839aada9dac740f1ae3fb820bae5/angband/src/borg/borg-caution.c#L832-L833), [vanilla assignments](https://github.com/diegoami/borg-rs/blob/efb6a2d0c8d7839aada9dac740f1ae3fb820bae5/angband/src/borg/borg-caution.c#L1003-L1025).

The ascent request regression covers the decision before movement. Morgoth
readiness or king status suppresses the ordinary up-stair request. A scary
monster can still request ascent without emitting the ordinary ascent
notes. Force descent suppresses new requests and preserves an inherited
request for the movement guard to handle.

[#662](https://github.com/diegoami/borg-rs/pull/662) covers the turn before descent.
At 60 percent mana, haste takes priority over resistance. With haste
active, two resistances permit the resistance spell and three suffice
for descent. Low mana or fleeing skips preparation. A successful cast
records its own no-rest duration and uses the turn before movement.

[#665](https://github.com/diegoami/borg-rs/pull/665) exercises an inherited
descent request with haste ready on a floor tile and an up stair. Both cases
leave the command queue and no-rest timer empty and preserve the request.

[#669](https://github.com/diegoami/borg-rs/pull/669) and
[#671](https://github.com/diegoami/borg-rs/pull/671) cover the stairs and Word
of Recall decision boundary ([#667](https://github.com/diegoami/borg-rs/issues/667)).
Caution rests first when Recall is pending and safe, ascends on a usable stair
underfoot, and reads Recall on the floor when no stair can be used. From the
floor, a reachable stair wins over fresh Recall. The flow commits its costs
and flee goal immediately, aims at the next step, and excludes occupied grids
while desperate. An unreachable stair leaves the committed map alone and
falls back to Recall. The executor applies stair requests at the check
boundary, and the engine owns the countdown. The fixtures also preserve the
patched ascent timestamp and the patched-nearest versus vanilla-farthest scan
of unoccupied stairs.

The Track O gate uses the following frozen references for the power margin.
Each C reference uses `p + 50 < borg.power` to skip the stack. Each Rust
reference preserves the strict comparison with `wrapping_add(50)`.

| Build | C reference | Rust reference |
| --- | --- | --- |
| Vanilla | [Angband upstream at `c14fa18b`](https://github.com/angband/angband/blob/c14fa18b0c94c29904ce834f243a5d2af1152935/src/borg/borg-store-sell.c#L1255) | [Track O donor at `efb6a2d0`](https://github.com/diegoami/borg-rs/blob/efb6a2d0c8d7839aada9dac740f1ae3fb820bae5/borg-rs/src/borg_store_sell.rs#L1361) |
| Patched | [Vendored Angband at `2505941e`](https://github.com/diegoami/borg-rs/blob/2505941e18a5b1fe0079eb5567d1682ac78f8000/angband/src/borg/borg-store-sell.c#L1282) | [Patched donor at `2505941e`](https://github.com/diegoami/borg-rs/blob/2505941e18a5b1fe0079eb5567d1682ac78f8000/borg-rs/src/borg_store_sell.rs#L1333) |

The [Rust implementation on main at `7f72eeea`](https://github.com/diegoami/borg-rs/blob/7f72eeeaf79f43ebef6148d841c8e27ced1a141d/borg-rs/src/borg_store_sell.rs#L1302)
uses the same comparison. The engine-free test exercises the exact
49/50/51 boundary. The source links identify the references used by the
parity gate.
