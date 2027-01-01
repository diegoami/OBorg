# Standalone recorder integration

`borg-rs` vendors angband-recorder v0.3.1 at
`88c9324b9958b7b08fad161841fb1a7fc0c2a3f4`. `recorder-pin.json` seals every
vendored file. Cargo and recorder-enabled CMake run the independent
[pin checker](../borg-rs/check-recorder-pin.py), which rejects missing,
changed, and extra vendor files as well as symlinked entries in the checked
tree. The recorder links through the existing Rust static library.

Configure with `-DSUPPORT_BORG_RECORDING=ON`. The consumer starts recording
before engine startup and attaches the terminal after frontend initialization.
Schema v2 captures file-date queries and save-menu enumeration alongside the
external inputs. Save writes use the current session's output path. Headless
runs produce a closing frame, and the same executable recomputes Borg keys
during replay.

`harness/check-recorder.py` covers fresh-game and loaded-save capture and replay,
the final frame and native save, forked checkpoints, and save-menu replay with
the live save directory empty. See the [schema v2 specification](../vendor/angband-recorder/spec/streams-v2.md)
for the native recording format.

Replay a historical schema-v1 recording with its original executable. To
inspect its streams, build the reader from
[angband-recorder v0.1.0](https://github.com/diegoami/angband-recorder/tree/c4986b26b9fd1c14852df4f1b7393d9030cf812a)
in a separate checkout. Use the vendored v0.3.1 reader to inspect schema-v2
streams. Consumer tools keep the frozen build, named profiles, death workflow,
and replay checks.

The tools suite skips GUI cases that require a fixture unless
`BORG_GUI_TEST_RECORDING` points to a completed GUI capture produced by
`harness/regress/gui-replay/run.py`.

The v2 host and integration checks build on [#91](https://github.com/diegoami/borg-rs/pull/91).

Schema v2 binds a recording to its executable. The existing human-takeover
workflow rebuilds an instrumented executable and remains available for
schema-v1 recordings. Schema-v2 recordings can replay in their original
executable.
