//! Read-only weighted stair probe from the pinned PBorg policy.
//!
//! Copyright (c) 1997 Ben Harrison, James E. Wilson, Robert A. Koeneke
//! Copyright (c) 2007-9 Andi Sidwell, Chris Carr, Ed Graham, Erik Osheim
//!
//! This work is free software; you can redistribute it and/or modify it
//! under the terms of either:
//!
//! a) the GNU General Public License as published by the Free Software
//!    Foundation, version 2, or
//!
//! b) the "Angband License":
//!    This software may be copied and distributed for educational, research,
//!    and not for profit purposes provided that this copyright and statement
//!    are included in all such copies.  Other copyrights may also apply.
//!
use std::{cmp::Reverse, collections::BinaryHeap};

use super::{borg_ddxy_ddd, loc, AUTO_MAX_X, AUTO_MAX_Y};

const FLIGHT_THREAT_WEIGHT: u64 = 5;
const BLOCK_DANGER_PERCENT: i64 = 50;

struct StairLabel {
    grid: loc,
    cost: u64,
    steps: i32,
}

struct StairGridIndex(usize);

impl From<loc> for StairGridIndex {
    fn from(grid: loc) -> Self {
        Self((grid.y * AUTO_MAX_X + grid.x) as usize)
    }
}

/// The straight-line number of king moves is a lower bound on both the
/// remaining moves and the remaining cost (100 per move before danger).
fn stair_moves_lower_bound(grid: loc, stairs: &[loc]) -> i32 {
    stairs
        .iter()
        .map(|goal| (goal.x - grid.x).abs().max((goal.y - grid.y).abs()))
        .min()
        .unwrap_or(0)
}

/// A* with both weighted cost and a move limit. A cheaper route to a
/// grid may use more moves, so keep each arrival that trades cost for moves.
/// Queue ties use fewer projected moves, then greater progress and insertion order.
fn least_cost_stair_path(
    start: loc,
    stairs: &[loc],
    depth: i32,
    mut enter: impl FnMut(loc) -> Option<u64>,
) -> bool {
    if stairs.is_empty() {
        return false;
    }
    let grid_count = (AUTO_MAX_Y * AUTO_MAX_X) as usize;
    let mut arrivals = vec![Vec::<usize>::new(); grid_count];
    let mut entry_costs = vec![None; grid_count];
    let mut labels = vec![StairLabel {
        grid: start,
        cost: 0,
        steps: 0,
    }];
    arrivals[StairGridIndex::from(start).0].push(0);
    let initial_moves = stair_moves_lower_bound(start, stairs);
    let mut queue = BinaryHeap::from([Reverse((
        100 * initial_moves as u64,
        initial_moves,
        Reverse(0),
        0,
    ))]);

    while let Some(Reverse((_, _, _, id))) = queue.pop() {
        let StairLabel {
            grid, cost, steps, ..
        } = labels[id];
        if !arrivals[StairGridIndex::from(grid).0].contains(&id) {
            continue;
        }
        if stairs.contains(&grid) {
            return true;
        }
        if steps >= depth {
            continue;
        }

        for i in 0..8 {
            let (dx, dy) = borg_ddxy_ddd(i);
            let next = loc {
                x: grid.x + dx,
                y: grid.y + dy,
            };
            if !(1..AUTO_MAX_X - 1).contains(&next.x) || !(1..AUTO_MAX_Y - 1).contains(&next.y) {
                continue;
            }
            let index = StairGridIndex::from(next).0;
            let next_steps = steps + 1;
            let remaining = stair_moves_lower_bound(next, stairs);
            if next_steps + remaining > depth {
                continue;
            }
            let Some(entry) = *entry_costs[index].get_or_insert_with(|| enter(next)) else {
                continue;
            };
            let next_cost = cost + entry;
            let at = &mut arrivals[index];
            if at
                .iter()
                .any(|&other| labels[other].cost <= next_cost && labels[other].steps <= next_steps)
            {
                continue;
            }
            at.retain(|&other| labels[other].cost < next_cost || labels[other].steps < next_steps);
            let next_id = labels.len();
            labels.push(StairLabel {
                grid: next,
                cost: next_cost,
                steps: next_steps,
            });
            at.push(next_id);
            queue.push(Reverse((
                next_cost + 100 * remaining as u64,
                next_steps + remaining,
                Reverse(next_cost),
                next_id,
            )));
        }
    }
    false
}

/// The frozen clean-path rule permits a route only if it can avoid awake
/// monsters and dangerous monsters ahead of the Borg, relative to the stair.
/// Testing each stair independently gives the same yes/no answer as trying
/// the weighted route first and searching all stairs again if it is blocked.
fn stair_reachable(
    start: loc,
    stairs: &[loc],
    mut enter: impl FnMut(loc) -> Option<u64>,
    mut blocked: impl FnMut(loc, loc) -> bool,
) -> bool {
    stairs.iter().any(|&stair| {
        least_cost_stair_path(start, &[stair], 249, |grid| {
            if blocked(grid, stair) {
                return None;
            }
            enter(grid)
        })
    })
}

fn step_cost(
    borg: &crate::borg::Borg,
    grid: &crate::borg_cave::BorgGrid,
    at: loc,
    avoid: bool,
    awake: bool,
    danger: impl FnOnce() -> i32,
) -> Option<u64> {
    let hp = borg.tr(crate::borg_headers::borg_trait_h::BI_CURHP);
    let twitchy = i32::from(borg.avoidance) > hp;
    if awake || super::spread_blocked(borg, grid, at, avoid, false, twitchy) {
        return None;
    }
    // Frozen PBorg weights danger equal to current HP at five extra steps.
    Some(100 + 100 * FLIGHT_THREAT_WEIGHT * danger().max(0) as u64 / hp.max(1) as u64)
}

fn monster_is_ahead(start: loc, monster: loc, stair: loc) -> bool {
    let steps = |at: loc| (at.x - stair.x).abs().max((at.y - stair.y).abs());
    steps(monster) < steps(start)
}

#[cfg(test)]
mod tests {
    #[test]
    fn flight_weights_match_the_frozen_profile() {
        crate::test_state::assert_frozen_setting("caution_stairs_flight_threat_weight", super::FLIGHT_THREAT_WEIGHT);
        crate::test_state::assert_frozen_setting("caution_stairs_block_danger_percent", super::BLOCK_DANGER_PERCENT);
    }

    use super::*;

    #[test]
    fn stair_probe_accepts_a_clean_detour_and_refuses_a_blocked_corridor() {
        let start = loc { x: 10, y: 10 };
        let stairs = [loc { x: 13, y: 10 }];
        let grid_cost =
            |g: loc| ((10..=13).contains(&g.x) && (9..=10).contains(&g.y)).then_some(100);
        assert!(stair_reachable(start, &stairs, grid_cost, |g, _| g.x == 11 && g.y == 10));
        assert!(!stair_reachable(start, &stairs, grid_cost, |g, _| g.x == 11));
        assert!(stair_reachable(start, &[start], |_| None, |_, _| false));
    }

    #[test]
    fn a_nearby_monster_must_be_ahead_to_block_the_route() {
        let start = loc { x: 10, y: 10 };
        let stair = loc { x: 14, y: 10 };
        assert!(monster_is_ahead(start, loc { x: 11, y: 11 }, stair));
        assert!(!monster_is_ahead(start, loc { x: 10, y: 11 }, stair));
    }
}

pub(crate) struct StairProbe<'a> {
    pub borg: &'a crate::borg::Borg,
    pub cave: &'a crate::borg_cave::CaveState,
    pub game: &'a crate::game_view::LiveGame,
    pub kills: &'a crate::borg_flow_kill::KillState,
}

impl StairProbe<'_> {
    pub(crate) fn reaches(
        &self,
        track: &crate::borg_flow_stairs::StairTrack,
        uphill: bool,
        danger_at: impl Fn(loc) -> i32,
        monster_danger: impl Fn(u8) -> i32,
    ) -> bool {
        use crate::borg_headers::borg_trait_h::{BI_CLEVEL, BI_CURHP, BI_LIGHT};
        let borg = self.borg;
        let avoid =
            uphill && borg.tr(BI_CLEVEL) <= 35 && borg.tr(BI_LIGHT) != 0 && !borg.status.desperate;
        let return_only =
            borg.goal.less && !borg.goal.leaving && !borg.goal.fleeing && !borg.status.desperate;
        let stairs: Vec<_> = (0..track.num.max(0) as usize)
            .map(|index| {
                let (y, x) = track.at(index);
                loc { x, y }
            })
            .filter(|&at| {
                self.game.in_bounds_fully(at)
                    && self.cave.grid(at).kill == 0
                    && (uphill
                        || return_only
                        || !crate::borg_flow_stairs::rising_holds_descent(borg, || danger_at(at)))
            })
            .collect();
        let hp = borg.tr(BI_CURHP).max(1);
        let mut blocks = [None; 256];
        stair_reachable(
            borg.c,
            &stairs,
            |at| {
                if !self.game.in_bounds_fully(at) {
                    return None;
                }
                let grid = self.cave.grid(at);
                let awake = grid.kill != 0 && self.kills.kills[usize::from(grid.kill)].awake;
                step_cost(borg, grid, at, avoid, awake, || danger_at(at))
            },
            |at, stair| {
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let nearby = loc {
                            x: at.x + dx,
                            y: at.y + dy,
                        };
                        if !self.game.in_bounds(nearby)
                            || (nearby != at && !monster_is_ahead(borg.c, nearby, stair))
                        {
                            continue;
                        }
                        let kill = self.cave.grid(nearby).kill;
                        if kill != 0
                            && self.kills.kills[usize::from(kill)].awake
                            && *blocks[usize::from(kill)].get_or_insert_with(|| {
                                100 * i64::from(monster_danger(kill)) >= BLOCK_DANGER_PERCENT * i64::from(hp)
                            })
                        {
                            return true;
                        }
                    }
                }
                false
            },
        )
    }
}
