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

const DAMAGE_WINDOW_TURNS: i32 = 30;

#[derive(Clone, Debug, Default)]
pub(crate) struct DamageWatch {
    turn: i32,
    depth: i32,
    hp: i32,
    potion_heal: i32,
    device_heal: i32,
    losses: Vec<(i32, i32)>,
}

impl DamageWatch {
    /// Record the damage seen since the prior dungeon think, allowing for healing.
    pub(crate) fn observe(&mut self, now: i32, depth: i32, hp: i32, max_hp: i32) {
        let same_episode = self.turn > 0
            && depth == self.depth
            && now >= self.turn
            && now - self.turn <= DAMAGE_WINDOW_TURNS;
        if !same_episode {
            self.losses.clear();
        } else if now > self.turn {
            let expected = (self.hp + self.potion_heal + self.device_heal).min(max_hp);
            self.losses.push((now, (expected - hp).max(0)));
        }
        self.losses
            .retain(|&(turn, _)| now - turn <= DAMAGE_WINDOW_TURNS);
        if now > self.turn || !same_episode {
            self.potion_heal = 0;
            self.device_heal = 0;
        }
        self.turn = now;
        self.depth = depth;
        self.hp = hp;
    }

    pub(crate) fn expect_heal(&mut self, hp: i32, device: bool) {
        if device {
            self.device_heal += hp;
        } else {
            self.potion_heal += hp;
        }
    }

    pub(crate) fn observe_message(&mut self, msg: &[u8]) {
        if matches!(
            msg,
            b"You failed to use the staff properly."
                | b"You failed to zap the rod properly."
                | b"That rod is still charging."
        ) || msg.ends_with(b"has no charges left.")
        {
            self.device_heal = 0;
        }
    }

    // The Phase Door verdict takes the maximum of this and known damage.
    #[allow(dead_code)]
    pub(super) fn peak(&self) -> i32 {
        self.losses.iter().map(|&(_, loss)| loss).max().unwrap_or(0)
    }
}

/// HEAL_HP uses the greater of its base and percentage of missing HP.
pub(crate) fn record_expected_heal(
    borg: &Borg,
    commands: &crate::borg_execute::CommandLog,
    items: &crate::borg_item_val::ItemValState,
    tval: u32,
    sval: i32,
) {
    use crate::borg_execute::{borg_record, Record};
    use crate::borg_headers::borg_trait_h::{BI_CURHP, BI_MAXHP};
    use crate::headers::list_tvals_h::{TV_POTION, TV_ROD, TV_STAFF};

    if !cfg!(feature = "pborg-policy") {
        return;
    }
    let heal = match tval {
        TV_POTION => [
            (items.sv_potion_cure_light, 20, 0),
            (items.sv_potion_cure_serious, 40, 0),
            (items.sv_potion_cure_critical, 60, 0),
            (items.sv_potion_healing, 300, 35),
            (items.sv_potion_star_healing, 1200, 0),
            (items.sv_potion_life, 5000, 0),
        ]
        .into_iter()
        .find(|&(subtype, _, _)| subtype == sval),
        TV_STAFF => [
            (items.sv_staff_cure_light, 20, 0),
            (items.sv_staff_healing, 300, 35),
            (items.sv_staff_holiness, 50, 0),
        ]
        .into_iter()
        .find(|&(subtype, _, _)| subtype == sval),
        TV_ROD if sval == items.sv_rod_healing => Some((sval, 500, 0)),
        _ => None,
    };
    if let Some((_, base, percent)) = heal {
        let missing = (borg.tr(BI_MAXHP) - borg.tr(BI_CURHP)).max(0);
        let hp = base.max(missing * percent / 100).min(missing);
        if hp > 0 {
            borg_record(
                commands,
                Record::PhaseExpectedHeal {
                    hp,
                    device: tval != TV_POTION,
                },
            );
        }
    }
}

#[cfg(test)]
mod damage_tests {
    use super::*;
    use crate::borg_headers::borg_trait_h::{BI_CURHP, BI_MAXHP};
    use crate::test_state::{carry, warrior_in_a_room};
    use crate::test_tables::{KIND_CLW, SV_POTION_CLW};

    #[test]
    fn lost_hp_counts_applied_healing_and_expires_at_the_donor_boundary() {
        crate::test_state::assert_frozen_setting("blind_damage_window", DAMAGE_WINDOW_TURNS);
        if !cfg!(feature = "pborg-policy") {
            return;
        }
        let mut st = warrior_in_a_room();
        st.item_val.sv_potion_cure_light = i32::from(SV_POTION_CLW);
        carry(&mut st, 0, KIND_CLW, 1, "a Potion of Cure Light Wounds");
        st.borg.trait_[BI_CURHP as usize] = 45;
        st.borg.trait_[BI_MAXHP as usize] = 80;
        st.borg.phase_damage_watch.observe(100, 2, 45, 80);
        assert!(crate::borg_item_use::borg_quaff_potion(
            &st,
            i32::from(SV_POTION_CLW)
        ));
        crate::borg_execute::apply_records(&mut st);
        let watch = &mut st.borg.phase_damage_watch;
        watch.observe(100, 2, 45, 80);
        watch.observe(110, 2, 49, 80);
        assert_eq!(watch.peak(), 16);
        watch.observe(140, 2, 49, 80);
        assert_eq!(watch.peak(), 16);
        watch.observe(141, 2, 49, 80);
        assert_eq!(watch.peak(), 0);
    }

    #[test]
    fn rejected_devices_leave_potion_credit_and_level_changes_clear_losses() {
        let mut watch = DamageWatch::default();
        watch.observe(100, 2, 20, 50);
        watch.expect_heal(10, false);
        watch.expect_heal(20, true);
        watch.observe_message(b"You failed to use the staff properly.");
        watch.observe(110, 2, 17, 50);
        assert_eq!(watch.peak(), 13);
        watch.observe(120, 3, 10, 50);
        assert_eq!(watch.peak(), 0);
    }
}
