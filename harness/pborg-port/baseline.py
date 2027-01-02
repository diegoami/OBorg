#!/usr/bin/env python3
"""Verify the frozen donor settings and run both policies in one Linux build."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
from itertools import zip_longest
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile

HERE = Path(__file__).resolve().parent
OBORG = HERE.parents[1]
OBORG_PIN = "b3744b3f47b92f41c562eea545577b9699932743"
PBORG_PIN = "aae9cd17dce26bfef687fec32966c564a2109bb1"
ANGBAND_PIN = "df767401d73577d5164d635fe8203eb5c95d0470"
SEED = 42
TURNS = 20_000
RACE = 0


def git(repo, *args):
    return subprocess.check_output(["git", "-C", repo, *args], text=True).strip()


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2, sort_keys=True) + "\n")


def export_tree(repo, pin, dest, files):
    dest.mkdir()
    archive = dest.with_suffix(".tar")
    subprocess.run(["git", "-C", repo, "archive", "-o", archive, pin, *files], check=True)
    with tarfile.open(archive) as stream:
        stream.extractall(dest, filter="data")
    archive.unlink()


def replace(file, old, new):
    text = file.read_text()
    if text.count(old) != 1:
        raise ValueError(f"{file}: expected one adapter insertion point")
    file.write_text(text.replace(old, new))


def run_logged(command, cwd, log, *, env=None, timeout=None):
    with log.open("w") as stream:
        result = subprocess.run(command, cwd=cwd, env=env, stdout=stream,
                                stderr=subprocess.STDOUT, timeout=timeout)
    if result.returncode:
        raise RuntimeError(f"exit {result.returncode} in {command[0]}, see {log}")


def freeze(pborg, out):
    result = {}
    for kind, module in [("parameters", "params"), ("settings", "borg_init")]:
        marker = "mod tests {\n"
        fixture = (HERE / f"{kind}.rs.inc").read_text()
        replace(pborg / f"borg-core/src/{module}.rs", marker, marker + fixture)
    run_logged(
        ["cargo", "test", "--locked", "--release", "-p", "borg-core", "export_oborg_port_"],
        pborg, out / "settings-export.log",
        env={**os.environ, "CARGO_TARGET_DIR": str(out / "export-target"),
             "OBORG_EXPORT_PARAMETERS": str(out / "parameters.json"),
             "OBORG_EXPORT_SETTINGS": str(out / "legacy-settings.json")},
    )
    registry = json.loads((out / "parameters.json").read_text())
    legacy = json.loads((out / "legacy-settings.json").read_text())
    common_settings = legacy["warrior"]
    for name, row in registry["classes"].items():
        result[name] = {
            "class_index": row["class_index"],
            "parameter_overrides": row["overrides"],
            "race_parameter_overrides": row["race_overrides"],
            "legacy_setting_overrides": {k: v for k, v in legacy[name].items()
                                         if common_settings[k] != v},
        }

    yaml = pborg / "harness/pborg.yaml"
    metadata = {
        "schema": "oborg-pborg-settings@1",
        "donor_commit": PBORG_PIN,
        "profile": {"path": "harness/pborg.yaml", "sha256": sha(yaml)},
        "scary_list": {"path": "harness/scary_monsters.txt",
                       "sha256": sha(pborg / "harness/scary_monsters.txt")},
        "core": "borg-rs",
        "common_race": "human",
        "common_class": "warrior",
        "parameters": registry["human_warrior"],
        "legacy_settings": common_settings,
        "classes": result,
    }
    write_json(out / "frozen-settings.json", metadata)
    return metadata, {name: row["human_receipt"] for name, row in registry["classes"].items()}


def build(pborg, oborg, out, jobs, features):
    # Expose the regular OBorg command body after the PBorg frontend has
    # already read the menu key. No action-selection code is changed.
    src = oborg / "borg-rs/src"
    marker = '    // The shop selector: "1"'
    replace(src / "borg_commands.rs", marker, """    do_comparison_command(st, cmd);
}

pub(crate) fn do_comparison_command(st: &mut BorgState, cmd: u8) {
""" + marker)
    replace(src / "engine.rs", '''#[no_mangle]
extern "C" fn do_cmd_borg() {
    enter(crate::borg_commands::do_cmd_borg)
}''', '''pub fn run_comparison_command(cmd: u8) {
    enter(|st| {
        st.borg.c = player_grid();
        crate::borg_commands::do_comparison_command(st, cmd);
    })
}''')
    lib = src / "lib.rs"
    lib.write_text(lib.read_text() + "\npub use engine::run_comparison_command;\n")

    dependency = 'borg-core = { path = "../borg-core" }'
    replace(pborg / "borg-reborn-rs/Cargo.toml", dependency, dependency + '\n'
            'oborg = { package = "borg-rs", path = "../../oborg-source/borg-rs", '
            f'features = {json.dumps(features)} }}')
    entry = 'extern "C" fn do_cmd_pborg(cmd: u8) {'
    replace(pborg / "borg-reborn-rs/src/engine.rs", entry, entry + '''
    if std::env::var_os("OBORG_PAIRED_BASELINE").is_some() {
        oborg::run_comparison_command(cmd);
        return;
    }
''')
    marker = "\tborg_started = true;"
    replace(pborg / "engine/frontend/main-borgh.c", marker, r'''    /* Paired test: save one starting character before either Borg runs. */
    const char *paired_save = getenv("OBORG_PAIRED_START_SAVE");
    if (paired_save) _exit(savefile_save(paired_save) ? 0 : 3);
    if (statelog_fp) {
        fprintf(statelog_fp, "pre-borg rng %u %u %u", (unsigned)Rand_quick,
                (unsigned)Rand_value, (unsigned)state_i);
        for (int i = 0; i < RAND_DEG; ++i)
            fprintf(statelog_fp, " %08x", (unsigned)STATE[i]);
        fputc('\n', statelog_fp);
        borgh_state();
    }
''' + marker)

    cargo_target = out / "build/cargo"
    # Cargo adds the local comparison crate to the copied lockfile. CMake
    # then builds using --locked, with recorder support off for both arms.
    run_logged(["cargo", "build", "--release", "-p", "borg-reborn-rs",
                "--features", "borgh", "--target-dir", cargo_target],
               pborg, out / "adapter-build.log")
    run_logged(["cmake", "-S", "engine", "-B", out / "build", "-DCMAKE_BUILD_TYPE=Release"],
               pborg, out / "configure.log")
    run_logged(["cmake", "--build", out / "build", "--parallel", str(jobs)],
               pborg, out / "engine-build.log")
    return out / "build/game/angband"


def play(binary, root, pborg, oborg, class_index, *, arm=None, start=None,
         seed=SEED, race=RACE, turns=TURNS):
    root.mkdir()
    for name in ("user", "save", "archive", "panic", "scores"):
        (root / name).mkdir()
    for name in ("pborg.yaml", "scary_monsters.txt"):
        shutil.copyfile(pborg / "harness" / name, root / "user" / name)
    shutil.copyfile(oborg / "harness/borg.txt", root / "user/borg.txt")
    env = {"PATH": os.environ["PATH"], "HOME": str(root), "TZ": "UTC", "LANG": "C.UTF-8",
           "LC_ALL": "C.UTF-8", "BORG_RUN_DIR": str(root)}
    command = [str(binary), "-mborgh", "-uBorg"]
    if start is None:
        command.append("-n")
        env["OBORG_PAIRED_START_SAVE"] = str(root / "start.save")
    command += [f"-d{name}={root / name}" for name in ("user", "save", "archive", "panic", "scores")]
    command += ["--", "-seed", str(seed), "-race", str(race), "-class", str(class_index),
                "-turns", str(turns), "-menu-letters", "-exact-turns",
                "-keylog", str(root / "keys.log"), "-msglog", str(root / "messages.log"),
                "-statelog", str(root / "state.log"), "-summary", str(root / "summary.json")]
    if start is not None:
        # Angband saves back to the loaded path at shutdown.
        starting_copy = root / "save/start.save"
        shutil.copyfile(start, starting_copy)
        if sha(starting_copy) != sha(start):
            raise ValueError(f"{root}: starting save copy differs from the original")
        command += ["-load", str(starting_copy), "-keep-load-rng"]
    if arm == "oborg":
        env["OBORG_PAIRED_BASELINE"] = "1"
    run_logged(command, binary.parent, root / "console.log", env=env, timeout=300)
    if start is None:
        return root / "start.save"
    return root


def first_difference(left, right):
    with left.open(errors="replace") as a, right.open(errors="replace") as b:
        for index, (x, y) in enumerate(zip_longest(a, b), 1):
            if x != y:
                return {"line": index, "pborg": x.removesuffix("\n") if x else None,
                        "oborg": y.removesuffix("\n") if y else None}
    return None


STREAMS = ("keys.log", "messages.log", "state.log")


def stream_hashes(run):
    return {stream: sha(run / stream) for stream in STREAMS}


def checked_repeats(primary, repeat):
    hashes = [stream_hashes(primary), stream_hashes(repeat)]
    if hashes[0] != hashes[1]:
        raise ValueError(f"{primary}: repeated streams differ")
    return hashes


def compare_baseline(original_root, candidate_root, candidate):
    original = json.loads((original_root / "baseline.json").read_text())
    if original != json.loads((HERE / "baseline.json").read_text()):
        raise ValueError("the original run must match the committed baseline report")
    for key in ("angband_commit", "angband_tree", "pborg_commit", "settings_sha256",
                "seed", "race_index", "turn_limit"):
        if original[key] != candidate[key]:
            raise ValueError(f"baseline and candidate differ in {key}")
    if original["classes"].keys() != candidate["classes"].keys():
        raise ValueError("baseline and candidate classes differ")
    classes = {}
    for name, row in candidate["classes"].items():
        baseline = original["classes"][name]
        for key in ("starting_save_sha256", "pre_borg_state"):
            if baseline[key] != row[key]:
                raise ValueError(f"{name}: baseline and candidate differ in {key}")
        repeats = {}
        for arm in ("pborg", "oborg"):
            primary = original_root / name / f"{arm}-1"
            repeat = original_root / name / f"{arm}-2"
            repeats[arm] = checked_repeats(primary, repeat)
            for run in (primary, repeat):
                summary = json.loads((run / "summary.json").read_text())
                if any(summary[k] != v for k, v in baseline["arms"][arm].items()):
                    raise ValueError(f"{run}: summary differs from committed baseline")
        if repeats["pborg"] != row["repeat_sha256"]["pborg"] or baseline["arms"]["pborg"] != row["arms"]["pborg"]:
            raise ValueError(f"{name}: the PBorg control changed")
        diffs = {}
        for stream in STREAMS:
            change = first_difference(original_root / name / "oborg-1" / stream,
                                      candidate_root / name / "oborg-1" / stream)
            if change is not None:
                change = {"line": change["line"], "baseline": change["pborg"], "candidate": change["oborg"]}
                if stream == "keys.log":
                    for side in ("baseline", "candidate"):
                        if change[side] is not None:
                            change[f"{side}_turn"] = int(change[side].split()[0])
            diffs[stream] = change
        classes[name] = {"baseline_repeat_sha256": repeats, "oborg_first_difference": diffs}
    return {"oborg_commit": original["oborg_commit"], "classes": classes}


def paired_class(name, class_info, templates, binary, out, receipts, *,
                 seed=SEED, race=RACE, turns=TURNS, case=None):
    pborg, oborg = templates
    root = out / (case or name)
    root.mkdir()
    index = class_info["class_index"]
    start_options = {"seed": seed, "race": race, "turns": turns}
    start = play(binary, root / "birth", pborg, oborg, index, **start_options)
    start_sha = sha(start)
    runs = {}
    repeat_sha256 = {}
    for arm in ("pborg", "oborg"):
        primary, repeat = [play(binary, root / f"{arm}-{i}", pborg, oborg, index,
                                arm=arm, start=start, **start_options) for i in (1, 2)]
        summaries = [json.loads((run / "summary.json").read_text()) for run in (primary, repeat)]
        for summary in summaries:
            summary.pop("wall_seconds")
        if summaries[0] != summaries[1]:
            raise ValueError(f"{name}/{arm}: repeat summary differed")
        repeat_sha256[arm] = checked_repeats(primary, repeat)
        summary = summaries[0]
        if not summary["loaded"] or summary["stop_reason"] not in ("turns", "death"):
            raise ValueError(f"{name}/{arm}: unexpected start/stop: {summary['stop_reason']}")
        if (summary["seed"], summary["race_idx"], summary["class_idx"]) != (seed, race, index):
            raise ValueError(f"{root}/{arm}: incorrect assigned birth")
        if not summary["exact_turns"] or (summary["stop_reason"] == "turns" and summary["game_turns"] != turns):
            raise ValueError(f"{root}/{arm}: exact cap mismatch")
        if sha(start) != start_sha:
            raise ValueError(f"{name}: starting save changed")
        if arm == "pborg":
            recorded = json.loads((primary / "settings-resolved.json").read_text())
            if recorded["class_index"] != index or recorded["effective_settings"] != receipts[name]:
                raise ValueError(f"{name}: PBorg runtime receipt differs from the frozen resolver")
        with (primary / "state.log").open() as stream:
            state = [stream.readline().removesuffix("\n") for _ in range(2)]
        if not state[0].startswith("pre-borg rng ") or not state[1]:
            raise ValueError(f"{name}/{arm}: missing pre-Borg state")
        runs[arm] = (primary, summary, state)

    p, ps, pstart = runs["pborg"]
    o, osummary, ostart = runs["oborg"]
    if pstart != ostart:
        raise ValueError(f"{name}: paired starts differed before policy activation")
    return {
        "starting_save_sha256": start_sha,
        "pre_borg_state": pstart,
        "first_difference": {stream: first_difference(p / stream, o / stream) for stream in STREAMS},
        "repeat_sha256": repeat_sha256,
        "arms": {arm: {k: summary[k] for k in ("game_turns", "keys", "max_clevel", "max_depth", "stop_reason")}
                 for arm, (_, summary, _) in runs.items()},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pborg", type=Path, help="clone containing the pinned Parametrized-Borg commit")
    parser.add_argument("output", type=Path, help="new directory for build and replay evidence")
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--oborg-candidate",
                        help="local commit to compare with the staged PBorg policy enabled")
    parser.add_argument("--assigned-starts", type=Path, help="frozen Zoo suite with assigned player starts")
    parser.add_argument("--baseline-run", type=Path,
                        help="raw runs for the committed shared-engine baseline")
    parser.add_argument("--write-settings", action="store_true", help="replace the committed snapshot after verification")
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    if args.assigned_starts and (args.baseline_run or not args.oborg_candidate):
        parser.error("--assigned-starts needs a candidate and has a separate baseline")
    if args.oborg_candidate and args.write_settings:
        parser.error("--write-settings is only for the pinned baseline")
    oborg_pin = OBORG_PIN
    features = ["vanilla-angband"]
    if args.oborg_candidate:
        oborg_pin = git(OBORG, "rev-parse", "--verify", "--end-of-options",
                        f"{args.oborg_candidate}^{{commit}}")
        features.append("pborg-policy")
    out = args.output.resolve()
    out.mkdir(parents=True)
    pborg, oborg = out / "pborg-source", out / "oborg-source"
    export_tree(args.pborg.resolve(), PBORG_PIN, pborg, [
        "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "borg-core", "borg-reborn-rs",
        "engine", "vendor/angband-recorder", "recorder-pin.json", "harness/pborg.yaml",
        "harness/pborg-legacy-defaults.yaml", "harness/scary_monsters.txt",
    ])
    export_tree(OBORG, oborg_pin, oborg, [
        "Cargo.toml", "Cargo.lock", "borg-rs", "vendor/angband-recorder",
        "recorder-pin.json", "harness/borg.txt",
    ])
    upstream = dict(line.split("=", 1) for line in (pborg / "engine/UPSTREAM").read_text().splitlines())
    if (upstream["commit"] != ANGBAND_PIN or
            upstream["tree"] != git(args.pborg.resolve(), "rev-parse", f"{PBORG_PIN}:engine/angband")):
        raise ValueError("unexpected upstream Angband pin or vendored tree")
    frozen, receipts = freeze(pborg, out)
    settings = HERE / "frozen-settings.json"
    if not args.write_settings and settings.read_bytes() != (out / settings.name).read_bytes():
        raise ValueError("resolved settings differ from the committed snapshot")
    binary = build(pborg, oborg, out, args.jobs, features)
    classes = sorted(frozen["classes"].items(), key=lambda item: item[1]["class_index"])
    if args.assigned_starts:
        suite = json.loads(args.assigned_starts.read_text())
        def assigned(start):
            name = start["class"].lower()
            case = str(start["seed"])
            try:
                result = paired_class(name, start, (pborg, oborg), binary, out, receipts,
                                      seed=start["seed"], race=start["race_index"],
                                      turns=suite["turn_limit"], case=case)
            except (OSError, ValueError, subprocess.SubprocessError) as error:
                result = {"error": str(error)}
            return case, {"start": start, **result}

        with ThreadPoolExecutor(max_workers=args.jobs) as pool:
            cases = dict(pool.map(assigned, suite["starts"]))
        report = {"suite": suite, "oborg_commit": oborg_pin, "oborg_features": features,
                  "pborg_commit": PBORG_PIN, "angband_commit": ANGBAND_PIN,
                  "angband_tree": upstream["tree"], "executable_sha256": sha(binary),
                  "settings_sha256": sha(settings), "cases": cases}
        write_json(out / "zoo-report.json", report)
        print((out / "zoo-report.json").read_text())
        if any("error" in row for row in cases.values()):
            raise SystemExit("Some paired Zoo cases failed")
        return

    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        results = dict(zip((name for name, _ in classes), pool.map(
            lambda item: paired_class(*item, (pborg, oborg), binary, out, receipts), classes),
            strict=True))
    report = {
        "oborg_commit": oborg_pin, "pborg_commit": PBORG_PIN, "angband_commit": ANGBAND_PIN,
        "angband_tree": upstream["tree"], "executable_sha256": sha(binary),
        "settings_sha256": sha(out / settings.name),
        "seed": SEED, "race_index": RACE, "turn_limit": TURNS,
        "classes": results,
    }
    report["scored_runs"] = sum(len(repeats) for row in results.values()
                                for repeats in row["repeat_sha256"].values())
    if args.oborg_candidate:
        report["oborg_features"] = features
    if args.baseline_run:
        report["baseline_comparison"] = compare_baseline(args.baseline_run.resolve(), out, report)
    write_json(out / "baseline.json", report)
    if args.write_settings:
        shutil.copyfile(out / settings.name, settings)
    print(out / "baseline.json")


if __name__ == "__main__":
    main()
