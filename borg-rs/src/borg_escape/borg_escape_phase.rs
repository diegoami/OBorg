//! Observations used by PBorg's adjacent-foe Phase Door rule.

use crate::borg::Borg;
use crate::borg_flow_kill::KillState;
use crate::borg_projection::borg_distance;

const PHASE_UNSEEN_ADJACENT: bool = true;
const PHASE_UNSEEN_BLOW_TURNS: i32 = 20;

/// Called for unseen melee hits and misses in the late reaction pass, as in PBorg.
pub(crate) fn remember_unseen_melee(borg: &mut Borg, who: &[u8], now: i32) {
    if [b"something".as_slice(), b"someone".as_slice()]
        .iter()
        .any(|name| {
            who.get(..name.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(name))
        })
    {
        borg.phase_unseen_attack = Some((now, borg.c));
    }
}

// Staged with the observations so the fight rule can distinguish known and unseen foes.
#[allow(dead_code)]
pub(super) fn adjacent_foes(borg: &Borg, kills: &KillState, now: i32) -> (bool, bool) {
    let known = kills
        .kills
        .iter()
        .take(kills.nxt.max(0) as usize)
        .skip(1)
        .any(|kill| kill.r_idx.0 != 0 && kill.awake && borg_distance(borg.c, kill.pos) <= 1);
    let unseen = PHASE_UNSEEN_ADJACENT
        && borg.phase_unseen_attack.is_some_and(|(turn, at)| {
            turn > 0 && now >= turn && now - turn <= PHASE_UNSEEN_BLOW_TURNS && at == borg.c
        });
    (known, unseen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::borg_flow_kill::BorgKill;
    use crate::headers::z_type_h::loc;

    #[test]
    fn known_neighbours_must_be_live_and_awake() {
        let borg = Borg {
            c: loc { x: 5, y: 5 },
            ..Borg::default()
        };
        let mut kills = KillState {
            kills: vec![BorgKill::default(); 2],
            nxt: 2,
            ..KillState::default()
        };
        kills.kills[1].pos = loc { x: 6, y: 6 };
        kills.kills[1].awake = true;
        assert_eq!(adjacent_foes(&borg, &kills, 101), (false, false));
        kills.kills[1].r_idx = crate::borg_types::RaceIdx(1);
        assert_eq!(adjacent_foes(&borg, &kills, 101), (true, false));
        kills.kills[1].awake = false;
        assert_eq!(adjacent_foes(&borg, &kills, 101), (false, false));
        kills.kills[1].awake = true;
        kills.kills[1].pos = loc { x: 7, y: 5 };
        assert_eq!(adjacent_foes(&borg, &kills, 101), (false, false));
    }

    #[test]
    fn unseen_melee_is_local_and_expires_after_the_frozen_window() {
        crate::test_state::assert_frozen_setting(
            "escape_phase_unseen_adjacent",
            i32::from(PHASE_UNSEEN_ADJACENT),
        );
        crate::test_state::assert_frozen_setting(
            "escape_phase_unseen_blow_turns",
            PHASE_UNSEEN_BLOW_TURNS,
        );

        let mut borg = Borg {
            c: loc { x: 5, y: 5 },
            ..Borg::default()
        };
        let kills = KillState::default();
        remember_unseen_melee(&mut borg, b"The orc", 100);
        assert_eq!(adjacent_foes(&borg, &kills, 100), (false, false));
        remember_unseen_melee(&mut borg, b"SOMEONE", 100);
        assert_eq!(adjacent_foes(&borg, &kills, 99), (false, false));
        assert_eq!(adjacent_foes(&borg, &kills, 120), (false, true));
        assert_eq!(adjacent_foes(&borg, &kills, 121), (false, false));
        borg.c.x += 1;
        assert_eq!(adjacent_foes(&borg, &kills, 110), (false, false));
    }
}
