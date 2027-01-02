# PBorg port baseline

OBorg starts from the reviewed Track O tree at [`b3744b3f`][oborg].
The PBorg donor is Parametrized-Borg at [`aae9cd17`][pborg], using its shipped
`harness/pborg.yaml` and the selected vendored Rust core. The two
policies retain their own shipped settings during the baseline runs.

## Frozen settings

[frozen-settings.json](frozen-settings.json) stores PBorg's effective numeric
settings for all nine classes. The exporter runs PBorg's own YAML parser,
parameter resolver, breeder-layer logic, and legacy settings validation.
It includes compiled defaults. It starts with the Human Warrior's maps, then
overlays the chosen class's differences and the chosen race's differences
for that class. Race differences are already resolved with class priority.
The source YAML and named scary-monster list are identified by commit, path
and SHA-256. No shell parameter overrides are applied.

The exported maps are a porting input. The baseline intentionally still runs
PBorg with its own YAML so each class's actual runtime receipt can be checked
against the resolver. The OBorg policy still reads its original `borg.txt`.

## Reproduce the paired run

From OBorg's repository root, with CMake, a C compiler, OpenSSL development
headers, Rust via rustup, and Python 3.12 or newer:

```sh
flock /tmp/angband-validation.lock python3 harness/pborg-port/baseline.py \
    /path/to/Parametrized-Borg /path/to/new/output
```

The driver exports both pins into the output directory. It uses PBorg's pinned
Angband `df767401`, engine patches, data and headless frontend in one
executable. The comparison adapter dispatches the same frontend command to
PBorg's shipped core or OBorg's upstream-compatible `vanilla-angband` core.
The adapter is applied only to the exported source. The gameplay policy in
OBorg's main tree is unchanged.

For each class the driver makes one native save before either policy is
activated. Every run loads a private copy because Angband can write back to
that path on exit. Both arms keep the save's RNG state and use the same
binary and game data.
The driver checks the pre-Borg RNG and player state, repeats each arm, compares
all three logs within each arm, verifies the runtime PBorg settings receipt,
and records the first difference between arms. The arms are expected to make
different gameplay choices. The report records those differences without
scoring one policy against the other. The suite covers a Human start for
each of the nine classes with seed 42 and a 20,000-turn cap.

[baseline.json](baseline.json) records the verified run for these pins.
The output directory keeps the build logs, saves, and raw evidence for
each repeat. The paired run covers the upstream-compatible engine.
OBorg's existing Track O checks cover its patched-donor lanes.

## Caution and escape release batch

[The first port milestone](https://github.com/diegoami/OBorg/milestone/1)
tracks eight donor changes on `release/pborg-caution`. Each change lands
there after its focused checks. At the end of the batch, review the
cumulative diff and the paired runs before promoting the release branch
to `main`.

### Pending Recall pilot

The `pborg-policy` Cargo feature stages PBorg's pending-Recall protection.
While Recall counts down, poison or a cut prevents the long rest. A fleeing
character that cannot rest gets the donor's healing retry through OBorg's
existing healing routine. The safe-rest
duration is already 500 turns in OBorg and in the frozen PBorg profile for
every class. PBorg's configurable recent-monster hold resolves to zero.
This slice leaves stair selection, starting Recall, and the engine's
countdown unchanged.

The shared-engine comparison can exercise this feature on a committed
OBorg revision:

```sh
flock /tmp/angband-validation.lock python3 harness/pborg-port/baseline.py \
    /path/to/Parametrized-Borg /path/to/new/output --oborg-candidate REVISION
```

The candidate uses `vanilla-angband,pborg-policy`. The two existing donor
profiles continue to run their regular parity checks. The focused
pending-Recall tests also run with the candidate feature enabled, covering
healthy, poisoned, and bleeding characters, with and without a flee goal,
plus a poisoned character who quaffs a potion during the wait.

[recall-pilot.json](recall-pilot.json) records the verified candidate at
`87990b4`. Across all nine classes, both policies reproduced on repeat and
their key, message, and state logs matched their own original baseline.
The targeted tests distinguish the new behavior from the unmodified
vanilla policy.

### Cumulative milestone evidence

[caution-milestone.json](caution-milestone.json) records the eight-change
candidate `bc6e755` on Angband `df767401`. All 36 runs reproduced on
repeat. The starting save and pre-policy state matched the original
baseline for every class. PBorg's key, message, and state logs were
byte-identical to its original baseline.

OBorg's keys and state changed for Necromancer and Ranger. Their first
different keys were at game turns 9,743 and 11,788. Six other classes
changed messages only, and Rogue's three streams matched the original.
The same cases reached the 20,000-turn cap in both batches. OBorg's Druid
and Mage died on the same turns in both batches. This fixed-seed replay
shows repeatability. The focused fixtures exercise the individual policy
boundaries.

### Review follow-up

The [independent review](https://github.com/diegoami/OBorg/pull/9#issuecomment-8304174132)
identified two flight decisions and a coverage gap. The follow-up in
[#13](https://github.com/diegoami/OBorg/pull/13) keeps a ranged opportunity
before a fresh flight Recall on both ordinary and scary levels. The
reachability probe applies the donor's down-stair gates in order: dungeon
light, scary-level bypass, then ordinary Recall restriction. Preparation,
food, and the legacy sale hold apply when an up stair is known.

At the pinned donor, the launcher helper already rejects nonpositive
damage. A compatible missile whose damage is zero therefore still lets
the Borg start Recall. Tests cover that case and the ordinary and scary
stair boundaries. A separate DL2 fixture exercises the recovery decision
with six and seven awake monsters, danger at and above the threshold, and
inactive and pending Recall.

The [review replay](caution-review.json) stores hashes for both repetitions,
same-start receipts, and the first OBorg divergence from the original
baseline by class and stream. The first_difference field compares the
PBorg and OBorg arms. The historical comparison is in baseline_comparison.
The PBorg control streams match the original baseline in every class.
To produce these receipts, pass the directory of original raw runs with
the baseline-run option:

    flock /tmp/angband-validation.lock python3 harness/pborg-port/baseline.py \
        /path/to/Parametrized-Borg /path/to/new/output \
        --oborg-candidate REVISION --baseline-run /path/to/original/run

The [Zoo classes-18 pilot](https://github.com/diegoami/borg-zoo/issues/1058)
uses separate assigned starts with an exact 100,000-turn cap in the same
shared-engine harness.

[oborg]: https://github.com/diegoami/OBorg/commit/b3744b3f47b92f41c562eea545577b9699932743
[pborg]: https://github.com/diegoami/Parametrized-Borg/commit/aae9cd17dce26bfef687fec32966c564a2109bb1
