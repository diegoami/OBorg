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

[oborg]: https://github.com/diegoami/OBorg/commit/b3744b3f47b92f41c562eea545577b9699932743
[pborg]: https://github.com/diegoami/Parametrized-Borg/commit/aae9cd17dce26bfef687fec32966c564a2109bb1
