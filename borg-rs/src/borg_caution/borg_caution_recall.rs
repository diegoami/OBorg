//! Flight Recall forecast from the frozen PBorg policy (GPL-2.0).

use std::collections::{BTreeSet, VecDeque};

use crate::borg::Borg;
use crate::borg_cave::CaveState;
use crate::borg_cave_util::borg_cave_floor_grid;
use crate::borg_flow_kill::KillState;
use crate::borg_headers::borg_trait_h::{
    BI_ARMOR, BI_CURHP, BI_DAM_RED, BI_ISPOISONED, BI_RPOIS, BI_VACID, BI_VCOLD, BI_VELEC, BI_VFIRE,
};
use crate::borg_io::NoteLog;
use crate::game_view::LiveGame;
use crate::headers::list_mon_race_flags_h::*;
use crate::headers::list_mon_spells_h::*;
use crate::headers::list_terrain_h::{FEAT_CLOSED, FEAT_NONE, FEAT_PERM, FEAT_RUBBLE};
use crate::headers::z_type_h::loc;
use crate::knowledge::{self, Race};

const RECALL_TICKS: f64 = 34.0;

#[derive(Default)]
struct Contact {
    damage: f64,
    ranged_risk: bool,
    unmodelled_blow: bool,
    poisons: bool,
}

fn contact(borg: &Borg, race: &Race) -> Contact {
    let mut forecast = Contact::default();
    for blow in race
        .blows
        .iter()
        .flatten()
        .take_while(|blow| blow.has_method)
    {
        let effect = blow
            .effect_name
            .as_deref()
            .map_or(&[] as &[u8], |name| name.to_bytes());
        forecast.unmodelled_blow |= effect == b"SHATTER" || effect.is_empty();
        forecast.poisons |= effect == b"POISON";
        let vulnerable = match effect {
            b"ACID" => borg.tr(BI_VACID) != 0,
            b"ELEC" => borg.tr(BI_VELEC) != 0,
            b"FIRE" => borg.tr(BI_VFIRE) != 0,
            b"COLD" => borg.tr(BI_VCOLD) != 0,
            _ => false,
        };
        let chance = i64::from((3 * race.level.max(1) + blow.hit_power).max(9));
        let hit_rate = 10_000 * (chance - i64::from(borg.tr(BI_ARMOR)) * 2 / 3).max(0) / chance;
        let hit_rate = hit_rate * 8300 / 10_000 + 1200;
        let average_tenths = i64::from(blow.base) * 10
            + i64::from(blow.dice) * i64::from(blow.sides + 1) * 5
            + i64::from(blow.m_bonus) * i64::from(race.level) * 10 / 128;
        forecast.damage += average_tenths.max(0) as f64 * hit_rate as f64 / 100_000.0
            * if vulnerable { 4.0 / 3.0 } else { 1.0 };
    }
    forecast.ranged_risk = (1..RSF_MAX).any(|spell| {
        !matches!(
            spell,
            RSF_HEAL
                | RSF_HEAL_KIN
                | RSF_SCARE
                | RSF_BLIND
                | RSF_CONF
                | RSF_DRAIN_MANA
                | RSF_FORGET
        ) && knowledge::flag_has(&race.spell_flags, spell as i32)
    });
    forecast
}

fn steps_to_contact(
    start: loc,
    player: loc,
    max_moves: i32,
    passable: impl Fn(loc) -> bool,
) -> Option<i32> {
    let adjacent = |at: loc| (at.x - player.x).abs().max((at.y - player.y).abs()) <= 1;
    if adjacent(start) {
        return Some(0);
    }
    let mut queue = VecDeque::from([(start, 0)]);
    let mut seen = BTreeSet::from([(start.x, start.y)]);
    while let Some((at, moves)) = queue.pop_front() {
        if moves >= max_moves {
            continue;
        }
        for dy in -1..=1 {
            for dx in -1..=1 {
                let next = loc {
                    x: at.x + dx,
                    y: at.y + dy,
                };
                if !seen.insert((next.x, next.y)) || !passable(next) {
                    continue;
                }
                if adjacent(next) {
                    return Some(moves + 1);
                }
                queue.push_back((next, moves + 1));
            }
        }
    }
    None
}

pub(super) fn can_survive(
    borg: &Borg,
    game: &LiveGame,
    cave: &CaveState,
    kills: &KillState,
    log: &NoteLog,
) -> bool {
    let energy =
        |speed: i32| f64::from(knowledge::extract_energy(speed.clamp(0, 199) as usize)).max(1.0);
    let player_energy = energy(game.notice().combat_speed);
    let player_actions = RECALL_TICKS * player_energy / 10.0;
    let mut exposure = 0.0;
    let mut unknown_risks = 0;
    let mut through_walls = false;
    let mut contact_rates = Vec::<f64>::new();
    let mut earliest_poison = RECALL_TICKS;
    let mut poison_timer = 0.0;
    for kill in kills.kills.iter().take(kills.nxt.max(0) as usize).skip(1) {
        if kill.r_idx.0 == 0
            || usize::from(kill.r_idx.0) >= knowledge::z_info().r_max.saturating_sub(1) as usize
        {
            continue;
        }
        let flag = |f| knowledge::race_flag_has(kill.r_idx, f);
        let race = knowledge::race(kill.r_idx);
        let forecast = contact(borg, race);
        let monster_energy = energy(i32::from(kill.forecast_speed));
        let pass_wall = flag(RF_PASS_WALL) || flag(RF_KILL_WALL);
        let open_door = flag(RF_OPEN_DOOR) || flag(RF_BASH_DOOR);
        let max_moves = if flag(RF_NEVER_MOVE) {
            0
        } else {
            (RECALL_TICKS * monster_energy / 10.0).ceil() as i32
        };
        let steps = steps_to_contact(kill.pos, borg.c, max_moves, |at| {
            if !game.in_bounds_fully(at) {
                return false;
            }
            let grid = cave.grid(at);
            match u32::from(grid.feat) {
                FEAT_PERM => false,
                FEAT_CLOSED => open_door || pass_wall,
                FEAT_NONE => true,
                _ => pass_wall || borg_cave_floor_grid(grid),
            }
        });
        let ranged = forecast.ranged_risk
            && (steps.is_some()
                || crate::borg_projection::borg_projectable_pure(cave, kill.pos, borg.c));
        let reachable =
            steps.is_some_and(|steps| f64::from(steps) * 10.0 < RECALL_TICKS * monster_energy);
        if (ranged || (reachable && forecast.unmodelled_blow)) && !flag(RF_MULTIPLY) {
            unknown_risks += 1;
        }
        if let Some(steps) = steps.filter(|_| reachable) {
            let time_to_contact = f64::from(steps) * 10.0 / monster_energy;
            let remaining = (RECALL_TICKS - time_to_contact).max(0.0);
            let stagger = 0.25 * f64::from(u8::from(flag(RF_RAND_25)))
                + 0.5 * f64::from(u8::from(flag(RF_RAND_50)));
            let rate = forecast.damage * monster_energy / player_energy
                * (1.0 - stagger * (7.0_f64 / 8.0).powi(5));
            let damage = rate * remaining * player_energy / 10.0;
            exposure += damage;
            if damage > 0.0 {
                contact_rates.push(rate);
                through_walls |= pass_wall;
            }
            if forecast.poisons {
                earliest_poison = earliest_poison.min(time_to_contact);
                poison_timer +=
                    (remaining * monster_energy / 10.0).ceil() * f64::from(5 + race.level.max(1));
            }
        }
    }
    let open = if through_walls {
        8
    } else {
        (-1..=1)
            .flat_map(|dy| (-1..=1).map(move |dx| (dx, dy)))
            .filter(|&(dx, dy)| dx != 0 || dy != 0)
            .filter(|&(dx, dy)| {
                let at = loc {
                    x: borg.c.x + dx,
                    y: borg.c.y + dy,
                };
                game.in_bounds(at)
                    && !(FEAT_RUBBLE..=FEAT_PERM).contains(&u32::from(cave.grid(at).feat))
            })
            .count()
    };
    contact_rates.sort_by(|a, b| b.total_cmp(a));
    let cap: f64 = contact_rates
        .into_iter()
        .take(open)
        .map(|rate| rate * player_actions)
        .sum();
    let poison_ticks = if borg.tr(BI_ISPOISONED) != 0 {
        RECALL_TICKS
    } else if borg.tr(BI_RPOIS) != 0 {
        0.0
    } else {
        (RECALL_TICKS - earliest_poison).min(poison_timer)
    };
    let hp = borg.tr(BI_CURHP);
    let total = exposure.min(cap)
        + poison_ticks * f64::from(1i32.saturating_sub(borg.tr(BI_DAM_RED)).max(0));
    if unknown_risks == 0 && total.is_finite() && total >= 0.0 && total < f64::from(hp) {
        return true;
    }
    crate::borg_io::borg_note(
        log,
        &format!("# Refusing flight Recall: {total:.2} expected HP lost in 34 ticks, {hp} HP available, {unknown_risks} unmodelled threats."),
    );
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn forecast_delay_matches_the_frozen_profile() {
        crate::test_state::assert_frozen_setting("caution_recall_survival_delay", super::RECALL_TICKS);
    }

    use super::*;

    #[test]
    fn recall_contact_routes_respect_the_move_limit_and_walls() {
        let monster = loc { x: 7, y: 5 };
        let player = loc { x: 5, y: 5 };
        assert_eq!(steps_to_contact(monster, player, 0, |_| true), None);
        assert_eq!(steps_to_contact(monster, player, 1, |_| true), Some(1));
        assert_eq!(steps_to_contact(monster, player, 10, |at| at.x > 6), None);
    }
}
