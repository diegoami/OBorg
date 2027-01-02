//! Observations used by PBorg's adjacent-foe Phase Door rule.

use crate::borg::Borg;
use crate::borg_flow_kill::KillState;
use crate::borg_projection::borg_distance;

const PHASE_UNSEEN_ADJACENT: bool = true;
const PHASE_LOST_DANGER_PERCENT: i32 = 100;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PhaseVerdict {
    Shoot,
    Fight,
    Phase,
}

/// Frozen PBorg lost-fight mode 0. The separately configurable paralyser
/// override is off in this profile. A newcomer can delay a known fight.
#[allow(dead_code)]
pub(super) fn fight_verdict(
    borg: &Borg,
    kills: &KillState,
    game: &crate::game_view::LiveGame,
    damage_only: impl FnOnce() -> i32,
    newcomer_waits: impl FnOnce(i32) -> bool,
) -> PhaseVerdict {
    let (known, unseen) = adjacent_foes(borg, kills, game.turn);
    if !known && !unseen {
        return PhaseVerdict::Shoot;
    }
    let danger = damage_only();
    let danger = if unseen {
        danger.max(borg.phase_damage_watch.peak())
    } else {
        danger
    };
    let hp = borg.tr(crate::borg_headers::borg_trait_h::BI_CURHP)
        - super::pending_phase_poison(borg, game);
    if i64::from(danger) * 100 >= i64::from(hp) * i64::from(PHASE_LOST_DANGER_PERCENT)
        && (!known || !newcomer_waits(hp))
    {
        PhaseVerdict::Phase
    } else {
        PhaseVerdict::Fight
    }
}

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

#[cfg(test)]
mod verdict_tests {
    use super::*;
    use crate::borg_danger::{borg_danger_as, Me};
    use crate::borg_headers::borg_trait_h::{BI_CURHP, BI_ISPOISONED};
    use crate::borg_types::RaceIdx;
    use crate::headers::list_player_timed_h::TMD_POISONED;
    use crate::test_state::{add_monster, warrior_in_a_room};
    use crate::test_tables::{FLOATING_EYE, GRIP};

    #[test]
    fn threshold_uses_poison_adjusted_hp_and_the_frozen_paralyser_switch() {
        for (setting, value) in [
            ("escape_phase_lost_test", 0),
            ("escape_phase_lost_damage_only", 1),
            (
                "escape_phase_lost_danger_percent",
                PHASE_LOST_DANGER_PERCENT,
            ),
            ("escape_phase_lost_poison_pending", 1),
            ("escape_paralyser_fight_lost", 0),
        ] {
            crate::test_state::assert_frozen_setting(setting, value);
        }

        let mut st = warrior_in_a_room();
        let at = st.borg.c;
        add_monster(&mut st, RaceIdx(FLOATING_EYE), at.x + 1, at.y, 11, true);
        let decide = |st: &crate::state::BorgState| {
            fight_verdict(
                &st.borg,
                &st.kills,
                &st.game,
                || borg_danger_as(st, &Me::of(st).for_hp_loss(), at, 1, true, true),
                |_| false,
            )
        };
        assert_eq!(decide(&st), PhaseVerdict::Fight);
        add_monster(&mut st, RaceIdx(GRIP), at.x - 1, at.y, 25, true);
        let damage = borg_danger_as(&st, &Me::of(&st).for_hp_loss(), at, 1, true, true);
        assert!(damage > 0);
        st.borg.trait_[BI_CURHP as usize] = damage + 1;
        assert_eq!(decide(&st), PhaseVerdict::Fight);
        st.borg.trait_[BI_CURHP as usize] = damage;
        assert_eq!(decide(&st), PhaseVerdict::Phase);
        st.borg.trait_[BI_CURHP as usize] = damage + 1;
        st.borg.trait_[BI_ISPOISONED as usize] = 1;
        st.game.timed[TMD_POISONED as usize] = 1;
        assert_eq!(decide(&st), PhaseVerdict::Phase);
    }

    #[test]
    fn unseen_damage_counts_only_while_the_attacker_can_be_adjacent() {
        let mut st = warrior_in_a_room();
        st.borg.trait_[BI_CURHP as usize] = 10;
        st.borg.phase_damage_watch.observe(90, 2, 20, 40);
        st.borg.phase_damage_watch.observe(100, 2, 10, 40);
        st.game.turn = 100;
        let verdict = |st: &crate::state::BorgState| {
            fight_verdict(
                &st.borg,
                &st.kills,
                &st.game,
                || 0,
                |_| panic!("no known foe"),
            )
        };
        assert_eq!(verdict(&st), PhaseVerdict::Shoot);
        remember_unseen_melee(&mut st.borg, b"Something", 100);
        assert_eq!(verdict(&st), PhaseVerdict::Phase);
        st.borg.c.x += 1;
        assert_eq!(verdict(&st), PhaseVerdict::Shoot);
    }
}
