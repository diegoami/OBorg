//! Port of `borg-caution.c`: try to be careful and not die when things are
//! dangerous.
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

use crate::headers::z_type_h::loc;
use crate::borg_types::Dir;
use crate::borg::BorgTime;
use crate::borg_cave_util::{borg_cave_floor_bold, borg_cave_floor_grid};
use crate::borg_danger::borg_danger;
use crate::borg_fight_defend::borg_defend;
use crate::borg_escape::{
    borg_safe_to_phase, borg_escape, borg_freedom, borg_recall, borg_surrounded,
};
use crate::borg_flow_stairs::{
    borg_dive_blocked_by_food, borg_flow_stair_less, borg_flow_stair_more, borg_prep_leave_level_spells, StairFlowCommit,
};
use crate::borg_inventory::borg_slot;
use crate::borg_execute::{borg_execute, borg_record, Command, Record};
use crate::borg_io::{borg_note, borg_note_bytes};
use crate::borg_item_use::{
    borg_activate_failure, borg_activate_item, borg_eat, borg_eat_food_any, borg_eat_unknown,
    borg_equips_staff_fail, borg_quaff_crit, borg_quaff_potion, borg_quaff_unknown,
    borg_read_scroll, borg_read_unknown, borg_use_staff, borg_use_staff_fail, borg_use_unknown,
    borg_zap_rod,
};
use crate::borg_item_val::borg_lookup_kind;
use crate::borg_item_wear::borg_backup_swap;
use crate::borg_light::{borg_maintain_light, BorgNeed};
use crate::borg_magic::{borg_spell, borg_spell_fail, borg_spell_legal};
use crate::borg_headers::borg_h::BORG_PLAYS_RISKY;
use crate::borg_headers::borg_magic_h::{
    BERSERK_STRENGTH, CURE_POISON, HEALING, HERBAL_CURING, HEROISM, HOLY_WORD, MINOR_HEALING,
    PHASE_DOOR, PORTAL, REMOVE_HUNGER, TELEPORT_LEVEL,
};
use crate::borg_headers::borg_trait_h::{
    BI_ACCW, BI_AESCAPE, BI_AEZHEAL, BI_AFUEL, BI_AHEAL, BI_AMISSILES, BI_ATELEPORT, BI_CDEPTH,
    BI_CLASS, BI_CLEVEL, BI_CRSFEAR, BI_CURHP, BI_CURSP, BI_ESP, BI_FOOD, BI_IFIRE,
    BI_ISAFRAID, BI_ISBLIND, BI_ISCONFUSED, BI_ISCUT, BI_ISFIXCON, BI_ISFIXDEX, BI_ISFIXINT,
    BI_ISFIXSTR, BI_ISFIXWIS, BI_ISHEAVYSTUN, BI_ISHUNGRY, BI_ISIMAGE, BI_ISPOISONED, BI_ISSTUN,
    BI_ISWEAK, BI_KING, BI_LIGHT, BI_MAXCLEVEL, BI_MAXDEPTH, BI_MAXHP, BI_MAXSP, BI_SPEED,
};
use crate::headers::list_options_h::OPT_birth_force_descend;
use crate::headers::list_player_timed_h::TMD_OPP_ACID;
use crate::headers::list_terrain_h::{FEAT_LAVA, FEAT_LESS, FEAT_MORE};
use crate::headers::list_tvals_h::{TV_MUSHROOM, TV_POTION, TV_ROD, TV_STAFF};
use crate::state::BorgState;

const CLASS_WARRIOR: i32 = 0;
const CLASS_MAGE: i32 = 1;
const CLASS_DRUID: i32 = 2;
const CLASS_PRIEST: i32 = 3;
const CLASS_NECROMANCER: i32 = 4;
const CLASS_PALADIN: i32 = 5;

/// `GOAL_FLEE` (borg-flow.h): flee the level.
const GOAL_FLEE: i32 = 7;

/// `borg_timer(t)`: game turns since `t`.
fn borg_timer(borg: &crate::borg::Borg, t: BorgTime) -> BorgTime {
    borg.time.now.wrapping_sub(t)
}

/// `INVEN_LIGHT` (`z_info->pack_size + 5`, the light slot of `borg_items`).
fn inven_light() -> usize {
    usize::from(crate::knowledge::z_info().pack_size) + 5
}

/// `borg.trait[BI_CURSP] = v` (the "pretend to have full mana" hacks).
fn set_cursp(st: &mut BorgState, v: i32) {
    st.borg.trait_[BI_CURSP as usize] = v;
}

/// The "am I bouncing between two grids" test of the retreat and back-away
/// scans: healthy, and (x, y) is where the Borg was two steps ago while it
/// was here three steps ago; or the anti-bounce counter is high.
fn bouncing(borg: &crate::borg::Borg, flow: &crate::borg_flow::FlowState, at: loc) -> bool {
    let (y, x) = (at.y, at.x);
    let ts = &flow.track_step;
    (borg.tr(BI_CURHP) >= borg.tr(BI_MAXHP) * 7 / 10
        && (ts.num > 2 && {
            let n2 = (ts.num - 2) as usize;
            let n3 = (ts.num - 3) as usize;
            ts.y[n2] == y && ts.x[n2] == x && ts.y[n3] == borg.c.y && ts.x[n3] == borg.c.x
        }))
        || borg.antibounce_count >= 300
}

/// A lone adjacent known monster that one blow would kill does not justify
/// retreat: swinging removes the threat outright, while retreating hands the
/// initiative back and lets a flee route walk straight back into reach.
/// Requires exactly one adjacent known kill, so a killable monster never
/// masks a dangerous one.
///
/// (Consumer improvement unit I-001, better-borg-c `4.2.6-impact-v10`.)
fn borg_adjacent_kill_in_one_blow(borg: &crate::borg::Borg, items: &crate::borg_item::ItemState, kills: &crate::borg_flow_kill::KillState) -> bool {
    if borg.tr(BI_ISAFRAID) != 0 {
        return false;
    }

    let mut adjacent = 0;
    let mut killable = 0;

    for i in 1..kills.nxt {
        let i = i32::from(i);
        let kill = &kills.kills[i as usize];

        if kill.r_idx == crate::borg_types::RaceIdx(0) {
            continue;
        }
        // C: `kill->r_idx >= z_info->r_max - 1`. `r_max` is a `uint16_t`
        // promoted to `int`, so the comparison is signed; with an empty
        // race table `r_max - 1` is -1 and every kill is skipped.
        if crate::knowledge::r_max() == 0 || i32::from(kill.r_idx.0) >= crate::knowledge::r_max() as i32 - 1 {
            continue;
        }
        if borg_timer(&borg, kill.when) > 2 {
            continue;
        }
        if crate::knowledge::distance(borg.c, kill.pos) != 1 {
            continue;
        }

        adjacent += 1;
        if crate::borg_fight_attack::borg_thrust_damage_one(&borg, &items, &kills, i) >= kill.power as i32 {
            killable += 1;
        }
    }

    adjacent == 1 && killable == 1
}

fn just_fled(now: crate::borg::BorgTime, when: crate::borg::BorgTime) -> bool {
    !cfg!(feature = "vanilla-angband") && when != 0 && now >= when && now.saturating_sub(when) < 5
}

const RECALL_REST_TURNS: i32 = 500;
const RECALL_DANGER_MULTIPLIER: i32 = 2;
const RECALL_CURE_LOSS: i32 = 100;
const RECALL_CURE_MIN_LOSS_PERCENT: i32 = 30;
const RECALL_HEAL_LOSS: i32 = 150;
const RECALL_PHASE_TOLERANCE: i32 = 50;

/// PBorg's frozen `caution_recall_wait_as_usual = 1` restores ordinary
/// decisions below DL1. Town and DL1 keep the Recall-specific guards.
pub(crate) fn recall_restricts(borg: &crate::borg::Borg) -> bool {
    borg.goal.recalling != 0 && (!cfg!(feature = "pborg-policy") || borg.tr(BI_CDEPTH) <= 1)
}

/// Be "cautious" and attempt to prevent death or dishonor.
///
/// Strategy:
///
///   (1) Caution
///   (1a) Analyze the situation
///   (1a1) try to heal
///   (1a2) try a defense
///   (1b) Teleport from danger
///   (1c) Handle critical stuff
///   (1d) Retreat to happy grids
///   (1e) Back away from danger
///   (1f) Heal various conditions
///
///   (2) Attack
///   (2a) Simulate possible attacks
///   (2b) Perform optimal attack
///
///   (3) Recover
///   (3a) Recover by spells/prayers
///   (3b) Recover by items/etc
///   (3c) Recover by resting
///
/// When in danger, attempt to "flee" by "teleport" or "recall", and if
/// this is not possible, attempt to "heal" damage, if needed, and else
/// attempt to "flee" by "running".
///
/// Whenever we are in a situation in which, even when fully healed, we
/// could die in a single round, we set the "goal.fleeing" flag, and if
/// we could die in two rounds, we set the "goal.leaving" flag.
///
/// In town, whenever we could die in two rounds if we were to stay still,
/// we set the "goal.leaving" flag.
///
/// We will also take stairs if we happen to be standing on them, and we
/// could die in two rounds.
///
/// (See borg-caution.c for the full commentary.)
pub fn borg_caution(st: &mut BorgState, rng: &mut dyn crate::rng::Draw) -> bool {
    let mut nasty = false;

    /*** Notice "nasty" situations ***/

    // About to run out of light is extremely nasty
    if st.borg.tr(BI_LIGHT) == 0 && st.items.items[inven_light()].timeout < 250 {
        nasty = true;
    }

    // Starvation, blindness, confusion, hallucination are nasty
    for f in [BI_ISWEAK, BI_ISBLIND, BI_ISCONFUSED, BI_ISIMAGE] {
        if st.borg.tr(f) != 0 {
            nasty = true;
        }
    }

    // if on level 100 and not ready for Morgoth, run
    if st.borg.tr(BI_CDEPTH) == 100
        && borg_timer(&st.borg, st.borg.time.level) < 10
        && !st.borg.morgoth_position
        && st.borg.ready_morgoth <= 0
        && st.borg.tr(BI_KING) == 0
    {
        // teleport level up to 99 to finish uniques
        if borg_spell(st, TELEPORT_LEVEL)
            || borg_read_scroll(st, st.item_val.sv_scroll_teleport_level)
            || borg_activate_item(st, st.act.tele_level)
        {
            borg_note(&st.log, "# Rising one dlevel (Not ready for Morgoth)");
            return true;
        }

        // Start leaving
        if !st.borg.goal.leaving {
            // Note
            borg_note(&st.log, "# Leaving (Not ready for Morgoth now)");

            // Start leaving
            st.borg.goal.set_leaving(true);
            if borg_flow_stair_less(st, GOAL_FLEE, false, StairFlowCommit::Immediate, rng) {
                return true;
            }
        }
    }

    /*** Evaluate local danger ***/

    // Monsters on all sides of me?
    let borg_surround = borg_surrounded(st);

    // Only allow three 'escapes' per level unless heading for morogoth
    // or fighting a unique, then allow 85.
    if ((st.borg.escapes > 3 && st.borg.mon.unique == 0 && st.borg.ready_morgoth == 0)
        || st.borg.escapes > 55)
        // No leaving if going after questors
        && st.borg.tr(BI_CDEPTH) <= 98
    {
        // Start leaving
        st.borg.goal.start_leaving(&st.log, "# Leaving (Too many escapes)");

        // Start fleeing
        if st.borg.escapes > 3 {
            st.borg.goal.start_fleeing(&st.log, "# Fleeing (Too many escapes)");
        }
    }

    // No hanging around if nasty here.
    if st.borg.mon.scary {
        // Note
        borg_note(&st.log, "# Scary guy on level.");

        // Start leaving
        st.borg.goal.start_leaving(&st.log, "# Leaving (Scary guy on level)");

        // Start fleeing
        st.borg.goal.start_fleeing(&st.log, "# Fleeing (Scary guy on level)");

        // Return to town quickly after leaving town
        if st.borg.tr(BI_CDEPTH) == 0 {
            st.borg.goal.set_fleeing_to_town(true);
        }
    }

    // Make a note if Ignoring monsters (no fighting)
    if st.borg.goal.ignoring {
        borg_note(&st.log, "# Ignoring combat with monsters.");
    }

    // Note if ignorig messages
    if st.borg.dont_react {
        borg_note(&st.log, "# Borg ignoring messges.");
    }

    // Look around
    let pos_danger = borg_danger(st, st.borg.c, 1, true, false);

    // Describe (briefly) the current situation
    // Danger (ignore stupid "fear" danger)
    if (pos_danger > i32::from(st.borg.avoidance) / 10
        || pos_danger
            > i32::from(
                st.danger.fear_region[(st.borg.c.y / 11) as usize][(st.borg.c.x / 11) as usize],
            )
        || st.borg.morgoth_position
        || st.borg.tr(BI_ISWEAK) != 0
        || st.borg.tr(BI_CDEPTH) == 100)
        && st.borg.tr(BI_KING) == 0
    {
        // Describe (briefly) the current situation
        let note = format!(
            "# Loc:{},{} Dep:{} Lev:{} HP:{}/{} SP:{}/{} Danger:p={}",
            st.borg.c.y,
            st.borg.c.x,
            st.borg.tr(BI_CDEPTH),
            st.borg.tr(BI_CLEVEL),
            st.borg.tr(BI_CURHP),
            st.borg.tr(BI_MAXHP),
            st.borg.tr(BI_CURSP),
            st.borg.tr(BI_MAXSP),
            pos_danger
        );
        borg_note(&st.log, &note);
        if st.borg.resistance != 0 {
            // Divides by borg_game_ratio like C (0 panics where C traps).
            let ratio = i32::from(st.traits.game_ratio);
            let note = format!(
                "# Protected by Resistance (borg turns:{}; game turns:{})",
                i32::from(st.borg.resistance) / ratio,
                st.game.timed(crate::borg_types::TmdIdx(TMD_OPP_ACID))
            );
            borg_note(&st.log, &note);
        }
        if st.borg.temp.shield {
            borg_note(&st.log, "# Protected by Mystic Shield");
        }
        if st.borg.temp.prot_from_evil {
            borg_note(&st.log, "# Protected by PFE");
        }
        if st.borg.morgoth_position {
            borg_note(&st.log, "# Protected by Sea of Runes.");
        }
        if st.borg.near.unique >= 10 {
            borg_note(&st.log, "# Questor Combat.");
        }
        if st.borg.status.anti_summon {
            borg_note(&st.log, "# Protected by anti-summon corridor.");
        }
    }
    // Comment on glyph and stairs
    note_standing(st);

    if !st.borg.goal.fleeing {
        // Start being cautious and trying to not die
        if st.borg.tr(BI_CLASS) == CLASS_MAGE
            && !st.borg.morgoth_position
            && !st.borg.status.anti_summon
            && st.borg.tr(BI_ISBLIND) == 0
            && st.borg.tr(BI_ISCUT) == 0
            && st.borg.tr(BI_ISPOISONED) == 0
            && st.borg.tr(BI_ISCONFUSED) == 0
        {
            // do some defense before running away
            if borg_defend(st, pos_danger, rng) {
                return true;
            }

            // try healing before running away
            if borg_heal(st, pos_danger, rng) {
                return true;
            }
        } else {
            // try healing before running away
            if borg_heal(st, pos_danger, rng) {
                return true;
            }

            // do some defense before running away!
            if borg_defend(st, pos_danger, rng) {
                return true;
            }
        }
    } else if !cfg!(feature = "vanilla-angband") && pos_danger < st.borg.tr(BI_CURHP) {
        // Fleeing, but this grid is survivable this round: still tend to
        // wounds, poison and cuts instead of staying untreated for the
        // rest of the level. The flee goal itself is untouched, and
        // borg_heal()'s own danger gates still apply.
        //
        // (Consumer improvement unit I-002, better-borg-c `4.2.6-impact-v10`.)
        if borg_heal(st, pos_danger, rng) {
            return true;
        }
    }

    // do some swapping before running away!
    if crate::borg_trait::borg_uses_swaps(st)
        && pos_danger > i32::from(st.borg.avoidance) / 3
        && borg_backup_swap(st, pos_danger)
    {
        return true;
    }

    // If I am waiting for recall, & safe, and not taking damage, stay put.
    // Patched carry 0151 and PBorg both refuse a long rest while poison
    // or cuts are dealing damage. PBorg also retries healing while fleeing.
    let guard_recall_rest = cfg!(feature = "pborg-policy") || !cfg!(feature = "vanilla-angband");
    let afflicted = guard_recall_rest
        && (st.borg.tr(BI_ISPOISONED) != 0 || st.borg.tr(BI_ISCUT) != 0);
    if st.borg.goal.recalling != 0
        && !afflicted
        && crate::borg_flow_misc::borg_check_rest(st, st.borg.c)
        && st.borg.tr(BI_CDEPTH) != 0
        && st.borg.tr(BI_ISHUNGRY) == 0
    {
        // rest here until lift off
        borg_note(&st.log, "# Resting for Recall.");
        borg_execute(&st.cmds, Command::RestTurns(RECALL_REST_TURNS));

        // I'm not in a store
        st.borg.in_shop = false;

        return true;
    }

    // Waiting for recall but not resting: the heal is skipped when fleeing
    // (0151, official `f514618`)
    if guard_recall_rest
        && st.borg.goal.fleeing
        && st.borg.goal.recalling != 0
        && borg_heal(st, pos_danger, rng)
    {
        return true;
    }

    // If I am waiting for recall in town
    if st.borg.goal.recalling != 0
        && st.borg.goal.recalling <= i32::from(st.traits.game_ratio) * 2
        && st.borg.tr(BI_CDEPTH) == 0
        && borg_prep_leave_level_spells(st)
    {
        return true;
    }

    /*** Danger ***/

    // Impending doom
    // Don't take off in the middle of a fight
    // just to restock and it is useless to restock
    // if you have just left town.
    if st.borg.near.unique == 0
        && borg_timer(&st.borg, st.borg.time.town) > 200
        && crate::borg_prepared::borg_restock_c(st, st.borg.tr(BI_CDEPTH)).is_some()
    {
        // Start leaving
        if !st.borg.goal.leaving {
            // Note
            let r = crate::borg_prepared::borg_restock_c(st, st.borg.tr(BI_CDEPTH));
            note_with_reason(&st.log, b"# Leaving (restock) ", r);

            // Start leaving
            st.borg.goal.set_leaving(true);
        }
        // Start fleeing
        if !st.borg.goal.fleeing
            && st.borg.tr(BI_ACCW) < 2
            && st.borg.tr(BI_FOOD) > 3
            && st.borg.tr(BI_AFUEL) > 2
            && borg_timer(&st.borg, st.borg.time.level) > 400
        {
            // Flee
            let r = crate::borg_prepared::borg_restock_c(st, st.borg.tr(BI_CDEPTH));
            note_with_reason(&st.log, b"# Fleeing (restock) ", r);

            // Start fleeing
            st.borg.goal.set_fleeing(true);
        }
    }
    // Excessive danger
    else if pos_danger > st.borg.tr(BI_CURHP) * 2 {
        // Start fleeing
        // do not flee level if going after Morgoth or fighting a unique
        if !st.borg.goal.fleeing
            && st.borg.near.unique == 0
            && st.borg.tr(BI_CLEVEL) < 50
            && !st.borg.status.vault
            && st.borg.tr(BI_CDEPTH) < 100
            && (if cfg!(feature = "vanilla-angband") {
                st.borg.ready_morgoth == 1
            } else {
                st.borg.ready_morgoth != 1
            })
        {
            // Note
            borg_note(&st.log, "# Fleeing (excessive danger)");

            // Start fleeing
            st.borg.goal.set_fleeing(true);
        }
    }
    // Potential danger (near death) in town
    else if st.borg.tr(BI_CDEPTH) == 0
        && pos_danger > st.borg.tr(BI_CURHP)
        && st.borg.tr(BI_CLEVEL) < 50
    {
        // Flee now
        st.borg.goal.start_leaving(&st.log, "# Leaving (potential danger)");
    }

    /*** Stairs ***/

    let avoidance = i32::from(st.borg.avoidance);
    let (mut stair_less, mut stair_more) = (st.borg.stair_less, st.borg.stair_more);
    // Leaving or Fleeing, take stairs
    if st.borg.goal.leaving || st.borg.goal.fleeing || st.borg.mon.scary {
        (stair_less, stair_more) = choose_stairs(st, pos_danger);
        borg_record(&st.cmds, Record::StairLess(stair_less));
        borg_record(&st.cmds, Record::StairMore(stair_more));
    }

    // Take stairs up
    if (stair_less || just_fled(st.borg.time.now, st.borg.time.flee_less)) && !st.game.opt(OPT_birth_force_descend) {
        // Usable stairs
        if u32::from(st.cave.grid(st.borg.c).feat) == FEAT_LESS {
            // Log it
            borg_note(&st.log, "# Leaving via up stairs.");

            // Take the stairs
            borg_execute(&st.cmds, Command::GoUp);

            // Success
            return true;
        }
    }

    if !cfg!(feature = "vanilla-angband") && stair_more && st.borg.tr(BI_CDEPTH) != 0
        && !st.borg.goal.fleeing && !st.borg.mon.scary && pos_danger <= avoidance
    {
        let up = st.stairs.less.num != 0;
        let depth = st.borg.tr(BI_CDEPTH) + 1;
        let blocked = up && (crate::borg_prepared::borg_prepared_c(st, depth).is_some()
            || borg_dive_blocked_by_food(&st.borg)
            || crate::borg_trip::legacy_sale_hold(st)
            || st.borg.tr(BI_LIGHT) == 0);
        if blocked {
            stair_more = false;
            borg_record(&st.cmds, Record::StairMore(false));
        }
    }

    // Take stairs down
    if (stair_more || just_fled(st.borg.time.now, st.borg.time.flee_more)) && !recall_restricts(&st.borg) {
        // Usable stairs
        if u32::from(st.cave.grid(st.borg.c).feat) == FEAT_MORE {
            if borg_prep_leave_level_spells(st) {
                return true;
            }

            // Take the stairs
            borg_execute(&st.cmds, Command::GoDown);

            // Success
            return true;
        }
    }

    /*** Deal with critical situations ***/

    // Require light
    if st.borg.tr(BI_LIGHT) == 0 {
        // No Lite, AND Not Glowing
        let need = borg_maintain_light(st);
        if need == BorgNeed::MetNeed {
            return true;
        } else if need == BorgNeed::UnmetNeed && st.borg.tr(BI_CDEPTH) != 0 {
            // Flee for fuel
            st.borg.goal.start_leaving(&st.log, "# Leaving (need fuel)");
        }
    }

    // Prevent starvation
    if st.borg.tr(BI_ISWEAK) != 0 {
        // Attempt to satisfy hunger
        if borg_eat_food_any(st) || borg_spell(st, REMOVE_HUNGER) || borg_spell(st, HERBAL_CURING)
        {
            // Success
            return true;
        }

        // Try to restore mana then cast the spell next round
        if borg_quaff_potion(st, st.item_val.sv_potion_restore_mana)
            || borg_activate_item(st, st.act.restore_mana)
        {
            return true;
        }

        // Flee for food
        if st.borg.tr(BI_CDEPTH) != 0 {
            st.borg.goal.start_leaving(&st.log, "# Leaving (need food)");
            st.borg.goal.start_fleeing(&st.log, "# Fleeing (need food)");
        }
    }

    // Prevent breeder explosions when low level
    if st.borg.near.breeder && st.borg.tr(BI_CLEVEL) < 15 {
        st.borg.goal.start_fleeing(&st.log, "# Fleeing (breeder level)");
    }

    /*** Flee on foot ***/

    // Desperation Head for stairs
    if (st.stairs.less.num != 0 || st.stairs.more.num != 0)
        && (st.borg.goal.fleeing
            || st.borg.mon.scary
            || (pos_danger > i32::from(st.borg.avoidance) && st.borg.tr(BI_CLEVEL) < 35))
        && desperate_for_stairs(st, pos_danger, rng)
    {
        return true;
    }

    // Strategic retreat
    //
    // Do not retreat if
    // 1) we are icky (poisoned, blind, confused etc
    // 2) we have boosted our avoidance because we are stuck
    // 3) we are in a Sea of Runes
    // 4) we are not in a vault
    let danger_test = pos_danger > i32::from(st.borg.avoidance) / 3;
    if may_move_away(st, danger_test, nasty, borg_surround, pos_danger, true)
        && retreat(st, pos_danger, borg_surround)
    {
        return true;
    }

    /*** Escape if possible ***/

    // Attempt to escape via spells
    if borg_escape(st, pos_danger, rng) {
        // increment the escapes this level counter
        st.borg.escapes = st.borg.escapes.wrapping_add(1);

        // Clear any Flow queues
        st.borg.goal.forget();

        // Success
        return true;
    }

    /*** Back away ***/
    // Do not back up if
    // 1) we are nasty (poisoned, blind, confused etc
    // 2) we are boosting our avoidance because we are stuck
    // 3) we are in a sweet Morgoth position (sea of runes)
    // 4) the monster causing concern is asleep
    // 5) we are not in a vault
    // 6) loads of HP
    let danger_test = pos_danger > i32::from(st.borg.avoidance) * 4 / 10;
    if may_move_away(st, danger_test, nasty, borg_surround, pos_danger, false)
        && back_away(st, pos_danger, borg_surround)
    {
        return true;
    }

    /*** Cures ***/

    // cure confusion, second check, first (slightly different) in
    // borg_heal
    if st.borg.tr(BI_ISCONFUSED) != 0 {
        if st.borg.tr(BI_MAXHP) - st.borg.tr(BI_CURHP) >= 300
            && (borg_quaff_potion(st, st.item_val.sv_potion_healing)
                || borg_quaff_potion(st, st.item_val.sv_potion_star_healing)
                || borg_quaff_potion(st, st.item_val.sv_potion_life))
        {
            borg_note(&st.log, "# Healing.  Confusion.");
            return true;
        }
        if borg_eat(st, TV_MUSHROOM as i32, st.item_val.sv_mush_cure_mind)
            || borg_quaff_potion(st, st.item_val.sv_potion_cure_serious)
            || borg_quaff_crit(st, false, rng)
            || borg_quaff_potion(st, st.item_val.sv_potion_healing)
            || borg_activate_item(st, st.act.cure_confusion)
            || borg_use_staff_fail(st, st.item_val.sv_staff_healing)
        {
            borg_note(&st.log, "# Healing.  Confusion.");
            return true;
        }
    }

    // Cure fear when afraid
    if (st.borg.tr(BI_ISAFRAID) != 0 && st.borg.tr(BI_CRSFEAR) == 0)
        && (rng.randint0(100) < 70
            || (st.borg.tr(BI_CLASS) == CLASS_WARRIOR && st.borg.tr(BI_AMISSILES) <= 0))
        && (borg_eat(st, TV_MUSHROOM as i32, st.item_val.sv_mush_cure_mind)
            || borg_quaff_potion(st, st.item_val.sv_potion_boldness)
            || borg_quaff_potion(st, st.item_val.sv_potion_heroism)
            || borg_quaff_potion(st, st.item_val.sv_potion_berserk)
            || borg_spell_fail(st, BERSERK_STRENGTH, 25) // berserk
            || borg_spell_fail(st, HEROISM, 25) // hero
            || borg_activate_item(st, st.act.cure_paranoia)
            || borg_activate_item(st, st.act.hero)
            || borg_activate_item(st, st.act.shero)
            || borg_activate_item(st, st.act.cure_mind)
            || borg_activate_item(st, st.act.rage_bless_resist)
            || borg_activate_item(st, st.act.rem_fear_pois)
            || borg_spell_fail(st, HOLY_WORD, 25))
    {
        return true;
    }

    /*** Note impending death XXX XXX XXX ***/

    // Flee from low hit-points
    if (st.borg.tr(BI_CURHP) < st.borg.tr(BI_MAXHP) / 3
        || (st.borg.tr(BI_CURHP) < st.borg.tr(BI_MAXHP) / 2
            && st.borg.tr(BI_CURHP) < st.borg.tr(BI_CLEVEL) * 3))
        && st.borg.tr(BI_ACCW) < 3
        && st.borg.tr(BI_AHEAL) < 1
        // Flee from low hit-points
        && st.borg.tr(BI_CDEPTH) != 0
        && rng.randint0(100) < 25
    {
        st.borg.goal.start_leaving(&st.log, "# Leaving (low hit-points)");
        st.borg.goal.start_fleeing(&st.log, "# Fleeing (low hit-points)");
    }

    // Flee from bleeding wounds or poison and no heals
    if (st.borg.tr(BI_ISCUT) != 0 || st.borg.tr(BI_ISPOISONED) != 0)
        && st.borg.tr(BI_CURHP) < st.borg.tr(BI_MAXHP) / 2
        // Flee from bleeding wounds
        && st.borg.tr(BI_CDEPTH) != 0
        && rng.randint0(100) < 25
    {
        st.borg.goal.start_leaving(&st.log, "# Leaving (bleeding/poison)");
        st.borg.goal.start_fleeing(&st.log, "# Fleeing (bleeding/poison)");
    }

    // Emergency check on healing.  Borg_heal has already been checked but
    // but we did not use our ez_heal potions.  All other attempts to save
    // ourselves have failed.  Use the ez_heal if I have it.
    if (st.borg.tr(BI_CURHP) < st.borg.tr(BI_MAXHP) / 10 // dangerously low HP -OR-
        || (pos_danger > st.borg.tr(BI_CURHP) // extreme danger -AND-
            && (st.borg.tr(BI_ATELEPORT) + st.borg.tr(BI_AESCAPE) <= 2
                && st.borg.tr(BI_CURHP) < st.borg.tr(BI_MAXHP) / 4))
        // low on escapes
        || (st.borg.tr(BI_AEZHEAL) > 5 && st.borg.tr(BI_CURHP) < st.borg.tr(BI_MAXHP) / 4)
        // moderate danger, lots of heals
        || (st.borg.tr(BI_MAXHP) - st.borg.tr(BI_CURHP) >= 600
            && st.borg.near.unique != 0
            && st.borg.tr(BI_CDEPTH) >= 85))
        // moderate danger, unique, deep
        && (borg_quaff_potion(st, st.item_val.sv_potion_star_healing)
            || borg_quaff_potion(st, st.item_val.sv_potion_healing)
            || borg_quaff_potion(st, st.item_val.sv_potion_life))
    {
        borg_note(&st.log, "# Using reserve EZ_Heal.");
        return true;
    }

    // Use "recall" to flee if possible
    if st.borg.goal.fleeing
        && !st.borg.goal.fleeing_to_town
        && st.borg.tr(BI_CDEPTH) >= 1
    {
        let defer_recall = cfg!(feature = "pborg-policy")
            && st.borg.goal.recalling == 0
            && (reachable_flight_stair(st)
                || (st.kills.kills.iter().take(st.kills.nxt.max(0) as usize).skip(1)
                        .any(|kill| crate::borg_fight_attack::ranged_candidate(&st.borg, &st.cave, kill))
                    && crate::borg_fight_attack::ranged_means(
                        crate::borg_danger::Means::of(st),
                        st.cfg(crate::borg_headers::borg_h::BORG_TOWN_PLAN) == 1,
                        || crate::borg_town_utility::Journey::of(st),
                    )));

        if !defer_recall
            && (!cfg!(feature = "pborg-policy")
                || st.borg.goal.recalling != 0
                || borg_caution_recall::can_survive(&st.borg, &st.game, &st.cave, &st.kills, &st.log))
            && borg_recall(st)
        {
            borg_note(&st.log, "# Fleeing the level (recall)");
            return true;
        }
    }

    // If I am waiting for recall,and in danger, buy time with
    // phase and cure_anythings.
    if let Some(horde) = recall_recovery(
        pos_danger,
        st.borg.avoidance,
        st.borg.goal.recalling != 0,
        recall_restricts(&st.borg),
        || crate::borg_fight_attack::recall_horde_needs_recovery(st, rng),
    ) {
        if buy_time_for_recall(st, rng, horde) {
            return true;
        }
    }

    // if I am gonna die next round, and I have no way to escape
    // use the unknown stuff (if I am low level).
    if pos_danger > st.borg.tr(BI_CURHP) * 4
        && st.borg.tr(BI_CLEVEL) < 20
        && st.borg.tr(BI_MAXSP) == 0
        && (borg_use_unknown(st)
            || borg_read_unknown(st)
            || borg_quaff_unknown(st)
            || borg_eat_unknown(&st.items, &st.log, &st.cmds))
    {
        return true;
    }

    // Nothing
    false
}

pub(crate) fn reachable_flight_stair(st: &mut BorgState) -> bool {
    let reaches = |st: &BorgState, up| {
        let probe = crate::borg_flow::borg_flow_stair_probe::StairProbe {
            borg: &st.borg,
            cave: &st.cave,
            game: &st.game,
            kills: &st.kills,
        };
        let track = if up { &st.stairs.less } else { &st.stairs.more };
        probe.reaches(track, up, |at| borg_danger(st, at, 1, true, false), |kill| {
            crate::borg_danger::borg_danger_one_kill(
                st, st.borg.c, 1, i32::from(kill), true, false,
            )
        })
    };
    if !st.game.opt(OPT_birth_force_descend) && reaches(st, true) {
        return true;
    }

    // The down flow uses the donor's gates in their original order.
    if st.stairs.more.num == 0 || (st.borg.tr(BI_LIGHT) == 0 && st.borg.tr(BI_CDEPTH) != 0) {
        return false;
    }
    if st.borg.mon.scary {
        return reaches(st, false);
    }
    if recall_restricts(&st.borg) {
        return false;
    }
    if st.stairs.less.num != 0
        && (crate::borg_prepared::borg_prepared_c(st, st.borg.tr(BI_CDEPTH) + 1).is_some()
            || borg_dive_blocked_by_food(&st.borg)
            || crate::borg_trip::legacy_sale_hold(st))
    {
        return false;
    }
    !crate::borg_flow_stairs::rising_holds_descent(&st.borg, || {
        borg_danger(st, st.borg.c, 1, true, false)
    }) && reaches(st, false)
}

/// `borg_note(format("<prefix>%s", reason))` for a `borg_restock()` reason.
/// A NULL reason prints as empty in Angband's `format()` (it cannot be NULL
/// here: the caller has just seen a non-NULL one for the same depth).
fn note_with_reason(log: &crate::borg_io::NoteLog, prefix: &[u8], reason: Option<Vec<u8>>) {
    let mut note = prefix.to_vec();
    note.extend_from_slice(reason.as_deref().unwrap_or(b""));
    borg_note_bytes(&log, &note);
}

/// Decide which stairs to take when leaving or fleeing (the body of the
/// "Leaving or Fleeing, take stairs" test of `borg_caution`).
/// The caller uses the requests immediately and records them for the next check.
fn choose_stairs(st: &mut BorgState, pos_danger: i32) -> (bool, bool) {
    let (mut stair_less, mut stair_more) = (st.borg.stair_less, st.borg.stair_more);
    let force_descend = st.game.opt(OPT_birth_force_descend);
    if st.borg.ready_morgoth == 0 && st.borg.tr(BI_KING) == 0 && !force_descend {
        stair_less = true;
        if st.borg.mon.scary {
            borg_note(&st.log, "# Fleeing and leaving the level. (scaryguy)");
        }
        if pos_danger > i32::from(st.borg.avoidance)
            && st.borg.tr(BI_CLEVEL) <= 49
            && u32::from(st.cave.grid(st.borg.c).feat) == FEAT_LESS
        {
            borg_note(&st.log, "# Leaving level,  Some danger but I'm on a stair.");
        }
    }

    if st.borg.mon.scary && !st.game.opt(OPT_birth_force_descend) {
        stair_less = true;
    }

    // Only go down if fleeing or prepared
    if st.borg.goal.fleeing {
        stair_more = true;
    }

    if crate::borg_prepared::borg_prepared_c(st, st.borg.tr(BI_CDEPTH) + 1).is_none() {
        stair_more = true;
    }

    // don't go down if we can go up and are hungry
    if st.stairs.less.num != 0
        && (st.borg.tr(BI_LIGHT) == 0
            || st.borg.tr(BI_ISHUNGRY) != 0
            || st.borg.tr(BI_ISWEAK) != 0
            || st.borg.tr(BI_FOOD) < 2)
    {
        stair_more = false;
    }

    // If I need to sell crap, then don't go down if I can go up
    if st.stairs.less.num != 0 && crate::borg_trip::legacy_sale_hold(st) {
        stair_more = false;
    }

    // Its ok to go one level deep if evading scary guy
    if st.borg.mon.scary {
        stair_more = true;
    }

    // if fleeing town, then dive
    if st.borg.tr(BI_CDEPTH) == 0 {
        stair_more = true;
    }
    (stair_less, stair_more)
}

/// Check danger before previewing attacks. Return whether to use the horde recovery order.
fn recall_recovery(
    danger: i32,
    avoidance: i16,
    pending: bool,
    restricted: bool,
    horde_needs_recovery: impl FnOnce() -> bool,
) -> Option<bool> {
    if danger <= i32::from(avoidance) * RECALL_DANGER_MULTIPLIER || !pending {
        return None;
    }
    let horde = cfg!(feature = "pborg-policy") && !restricted && horde_needs_recovery();
    (restricted || horde).then_some(horde)
}

/// Buy time while waiting for recall in danger: mana, phase door, cure
/// potions (the last block but one of `borg_caution`).
fn buy_time_for_recall(st: &BorgState, rng: &mut dyn crate::rng::Draw, horde: bool) -> bool {
    // `CURSP < MAXSP / 4` (before milestone6 patch 0054 C compared the
    // current mana with itself, true only for negative mana). The vanilla
    // build keeps the stock comparison (#497).
    let stock = cfg!(feature = "vanilla-angband") && !cfg!(feature = "pborg-policy");
    let low_mana_limit = if stock { st.borg.tr(BI_CURSP) } else { st.borg.tr(BI_MAXSP) } / 4;
    if st.borg.tr(BI_ISCONFUSED) == 0
        && st.borg.tr(BI_ISBLIND) == 0
        && st.borg.tr(BI_MAXSP) > 60
        && st.borg.tr(BI_CURSP) < low_mana_limit
        && (borg_quaff_potion(st, st.item_val.sv_potion_restore_mana)
            || borg_activate_item(st, st.act.restore_mana))
    {
        borg_note(&st.log, "# Buying time waiting for Recall.(1)");
        return true;
    }

    if borg_safe_to_phase(st, RECALL_PHASE_TOLERANCE, 1, rng)
        && (borg_read_scroll(st, st.item_val.sv_scroll_phase_door)
            || borg_spell_fail(st, PHASE_DOOR, 30)
            || borg_spell_fail(st, PORTAL, 30)
            || borg_activate_item(st, st.act.tele_phase))
    {
        borg_note(&st.log, "# Buying time waiting for Recall.(2)");
        return true;
    }

    let lost = st.borg.tr(BI_MAXHP) - st.borg.tr(BI_CURHP);
    let wounded = !cfg!(feature = "pborg-policy")
        || i64::from(lost) * 100 >= i64::from(RECALL_CURE_MIN_LOSS_PERCENT) * i64::from(st.borg.tr(BI_MAXHP).max(1));
    let big_heal = || borg_zap_rod(st, st.item_val.sv_rod_healing)
        || borg_quaff_potion(st, st.item_val.sv_potion_healing)
        || borg_quaff_potion(st, st.item_val.sv_potion_star_healing)
        || borg_quaff_potion(st, st.item_val.sv_potion_life);

    if horde && lost > RECALL_HEAL_LOSS && big_heal() {
        borg_note(&st.log, "# Buying time waiting for Recall.(4)");
        return true;
    }

    if (lost < RECALL_CURE_LOSS || horde)
        && wounded
        && (borg_quaff_crit(st, true, rng)
            || borg_quaff_potion(st, st.item_val.sv_potion_cure_serious)
            || borg_quaff_potion(st, st.item_val.sv_potion_cure_light))
    {
        borg_note(&st.log, "# Buying time waiting for Recall.(3)");
        return true;
    }

    if lost > RECALL_HEAL_LOSS
        && (big_heal()
            || ((!horde || wounded)
                && (borg_quaff_crit(st, true, rng)
                    || borg_quaff_potion(st, st.item_val.sv_potion_cure_serious)
                    || borg_quaff_potion(st, st.item_val.sv_potion_cure_light))))
    {
        borg_note(&st.log, "# Buying time waiting for Recall.(4)");
        return true;
    }
    false
}

#[cfg(test)]
mod engine_free_tests {
    //! Caution runs without the engine (Track O, O7): no engine is linked
    //! into the tests (`engine_free.rs`), so a call into it would abort.
    use crate::borg_execute::Command;

    #[test]
    fn caution_uses_readiness_before_preparedness_and_scary_overrides_hunger() {
        use crate::borg_headers::borg_h::BORG_USES_DYNAMIC_CALCS;
        use crate::borg_headers::borg_trait_h::{BI_FOOD, BI_GOLD};

        let mut st = crate::test_state::warrior_in_a_room();
        st.core.cfg[BORG_USES_DYNAMIC_CALCS as usize] = 1;
        st.borg.ready_morgoth = -1;
        st.borg.trait_[BI_FOOD as usize] = 1;
        st.borg.trait_[BI_GOLD as usize] = 25_000;
        st.stairs.less.num = 1;

        assert_eq!(super::choose_stairs(&mut st, 0), (false, false));
        assert_eq!(st.borg.ready_morgoth, 0);
        assert_eq!(super::choose_stairs(&mut st, 0), (true, false));

        st.borg.mon.scary = true;
        assert_eq!(super::choose_stairs(&mut st, 0), (true, true));
        assert!(!st.borg.stair_less && !st.borg.stair_more);
    }

    #[test]
    fn caution_checks_sale_hold_only_with_an_up_stair_before_the_scary_override() {
        use crate::borg_headers::borg_h::BORG_USES_DYNAMIC_CALCS;
        use crate::borg_headers::borg_trait_h::{BI_ACLW, BI_FOOD, BI_ISHUNGRY, BI_ISWEAK, BI_LIGHT};
        use crate::test_state::{carry, snapshot, think_before_dungeon, warrior_in_a_room};
        use crate::test_tables::{KIND_CLW, SV_POTION_CLW};

        for (case, up_stairs, stacks, scary, expected_down, expected_clw) in [
            ("no up stair", 0, 13, false, true, 1),
            ("below sale threshold", 1, 12, false, true, 120),
            ("sale hold", 1, 13, false, false, 130),
            ("scary override", 1, 13, true, true, 130),
        ] {
            let mut st = warrior_in_a_room();
            st.core.cfg[BORG_USES_DYNAMIC_CALCS as usize] = 1;
            st.item_val.sv_potion_cure_light = i32::from(SV_POTION_CLW);
            for slot in 0..stacks {
                carry(&mut st, slot, KIND_CLW, 10, "Cure Light Wounds");
                st.items.items[slot].value = 1000;
            }
            snapshot(&mut st);
            think_before_dungeon(&mut st);
            assert!(st.borg.tr(BI_LIGHT) > 0);
            assert_eq!((st.borg.tr(BI_ISHUNGRY), st.borg.tr(BI_ISWEAK)), (0, 0), "{case}");
            st.borg.trait_[BI_FOOD as usize] = 2;
            st.borg.trait_[BI_ACLW as usize] = 1;
            st.borg.goal.fleeing = true;
            st.borg.mon.scary = scary;
            st.stairs.less.num = up_stairs;

            let (_, stair_more) = super::choose_stairs(&mut st, 0);
            assert_eq!(stair_more, expected_down, "{case}");
            // The restoring notice refreshes the sentinel only after a trial.
            assert_eq!(st.borg.tr(BI_ACLW), expected_clw, "{case}");
        }
    }

    #[test]
    fn caution_chooses_ascent_from_readiness_and_the_scary_override() {
        use crate::borg_headers::borg_h::BORG_USES_DYNAMIC_CALCS;
        use crate::borg_headers::borg_trait_h::BI_KING;

        const SCARY: &str = "# Fleeing and leaving the level. (scaryguy)";
        const DANGER: &str = "# Leaving level,  Some danger but I'm on a stair.";

        let cases: [(_, _, _, _, _, _, _, &[&str]); 7] = [
            ("ordinary ascent", 0, false, false, false, false, true, &[DANGER]),
            ("Morgoth ready", 1, false, false, false, false, false, &[]),
            ("king", 0, true, false, false, false, false, &[]),
            ("ordinary and scary", 0, false, true, false, false, true, &[SCARY, DANGER]),
            ("scary overrides readiness and king", 1, true, true, false, false, true, &[]),
            ("force descent suppresses new requests", 0, false, true, true, false, false, &[]),
            ("force descent preserves inherited request", 0, false, true, true, true, true, &[]),
        ];
        for (case, ready, king, scary, force_descend, inherited, expected_request, notes) in cases {
            let mut st = crate::test_state::warrior_in_a_room_with(|game| {
                game.opts[super::OPT_birth_force_descend as usize] = force_descend;
            });
            st.core.cfg[BORG_USES_DYNAMIC_CALCS as usize] = 1;
            st.borg.ready_morgoth = ready;
            st.borg.trait_[BI_KING as usize] = i32::from(king);
            st.borg.mon.scary = scary;
            st.borg.stair_less = inherited;
            st.borg.avoidance = 10;
            st.cave.grid_mut(st.borg.c).feat = super::FEAT_LESS as u8;

            let (stair_less, _) = super::choose_stairs(&mut st, 11);

            assert_eq!(stair_less, expected_request, "{case}");
            assert_eq!(st.borg.stair_less, inherited, "{case}");
            let log = st.log.pending();
            let ascent_notes: Vec<_> = log.iter()
                .map(String::as_str)
                .filter(|note| matches!(*note, SCARY | DANGER))
                .collect();
            assert_eq!(ascent_notes, notes, "{case}");
        }
    }

    #[test]
    fn caution_uses_new_stair_requests_in_the_same_check() {
        use crate::borg_execute::Record;
        use crate::borg_headers::borg_h::BORG_USES_DYNAMIC_CALCS;

        for (feat, command, request) in [
            (super::FEAT_LESS, Command::GoUp, Record::StairLess(true)),
            (super::FEAT_MORE, Command::GoDown, Record::StairMore(true)),
        ] {
            let mut st = crate::test_state::warrior_in_a_room();
            st.core.cfg[BORG_USES_DYNAMIC_CALCS as usize] = 1;
            st.borg.goal.set_leaving(true);
            st.borg.ready_morgoth = 0;
            st.cave.grid_mut(st.borg.c).feat = feat as u8;
            let mut rng = crate::rng::QuickRng { value: 7 };

            assert!(super::borg_caution(&mut st, &mut rng));
            assert_eq!(st.cmds.recorded(), [command]);
            assert!(!st.borg.stair_less && !st.borg.stair_more);
            assert!(st.cmds.records().contains(&request));
            crate::borg_execute::apply_records(&mut st);
            assert!(st.borg.stair_less && st.borg.stair_more);
        }
    }

    #[test]
    fn caution_orders_the_patched_dive_food_sale_and_light_checks() {
        use crate::borg_execute::Record;
        use crate::borg_headers::borg_h::BORG_USES_DYNAMIC_CALCS;
        use crate::borg_headers::borg_trait_h::{BI_ACLW, BI_FOOD, BI_ISHUNGRY, BI_ISWEAK, BI_LIGHT};
        use crate::test_state::{carry, snapshot, think_before_dungeon, warrior_in_a_room};
        use crate::test_tables::{KIND_CLW, SV_POTION_CLW};

        let patched = !cfg!(feature = "vanilla-angband");
        for (case, up_stairs, food, stacks, has_light, blocked, count_runs) in [
            ("no up stair", 0, 2, 13, true, false, false),
            ("low food", 1, 1, 13, true, true, false),
            ("below sale threshold", 1, 2, 12, true, false, true),
            ("sale hold", 1, 2, 13, true, true, true),
            ("no light after sale count", 1, 2, 12, false, true, true),
        ] {
            let mut st = warrior_in_a_room();
            st.core.cfg[BORG_USES_DYNAMIC_CALCS as usize] = 1;
            st.item_val.sv_potion_cure_light = i32::from(SV_POTION_CLW);
            for slot in 0..stacks {
                carry(&mut st, slot, KIND_CLW, 10, "Cure Light Wounds");
                st.items.items[slot].value = 1000;
            }
            if !has_light {
                st.items.items[super::inven_light()] = crate::borg_item::blank_item();
            }
            snapshot(&mut st);
            think_before_dungeon(&mut st);
            assert_eq!(st.borg.tr(BI_LIGHT) > 0, has_light, "{case}");
            assert_eq!((st.borg.tr(BI_ISHUNGRY), st.borg.tr(BI_ISWEAK)), (0, 0), "{case}");
            let carried_potions = st.borg.tr(BI_ACLW);
            assert_eq!(carried_potions, stacks as i32 * 10);
            st.borg.trait_[BI_FOOD as usize] = food;
            // Only a completed sale count restores this trait from the pack.
            st.borg.trait_[BI_ACLW as usize] = 1;
            st.borg.stair_more = true;
            st.stairs.less.num = up_stairs;
            st.cave.grid_mut(st.borg.c).feat = super::FEAT_MORE as u8;
            let mut rng = crate::rng::QuickRng { value: 7 };

            super::borg_caution(&mut st, &mut rng);

            let canceled = patched && blocked;
            assert_eq!(st.cmds.records().contains(&Record::StairMore(false)), canceled, "{case}");
            assert_eq!(st.cmds.recorded().contains(&Command::GoDown), !canceled, "{case}");
            let expected_potions = if patched && count_runs { carried_potions } else { 1 };
            assert_eq!(st.borg.tr(BI_ACLW), expected_potions, "{case}");
        }
    }

    #[test]
    fn caution_preserves_descent_in_town_and_while_fleeing() {
        use crate::borg_execute::Record;
        use crate::borg_headers::borg_h::BORG_USES_DYNAMIC_CALCS;
        use crate::borg_headers::borg_trait_h::{BI_ACLW, BI_CDEPTH, BI_FOOD, BI_LIGHT};
        use crate::test_state::{carry, snapshot, think_before_dungeon, warrior_in_a_room_with};
        use crate::test_tables::{KIND_CLW, SV_POTION_CLW};

        for (case, depth, fleeing) in [("town", 0, false), ("fleeing", 5, true)] {
            let mut st = warrior_in_a_room_with(|view| view.notice.as_mut().unwrap().depth = depth);
            st.core.cfg[BORG_USES_DYNAMIC_CALCS as usize] = 1;
            st.item_val.sv_potion_cure_light = i32::from(SV_POTION_CLW);
            for slot in 0..12 {
                carry(&mut st, slot, KIND_CLW, 10, "Cure Light Wounds");
                st.items.items[slot].value = 1000;
            }
            if depth == 0 {
                st.items.items[super::inven_light()] = crate::borg_item::blank_item();
            }
            snapshot(&mut st);
            think_before_dungeon(&mut st);
            assert_eq!(st.borg.tr(BI_CDEPTH), i32::from(depth), "{case}");
            assert_eq!(st.borg.tr(BI_LIGHT) > 0, fleeing, "{case}");
            st.borg.trait_[BI_FOOD as usize] = 2;
            st.borg.trait_[BI_ACLW as usize] = 1;
            st.borg.goal.fleeing = fleeing;
            st.borg.stair_more = true;
            st.stairs.less.num = 1;
            st.cave.grid_mut(st.borg.c).feat = super::FEAT_MORE as u8;
            let mut rng = crate::rng::QuickRng { value: 7 };

            assert!(super::borg_caution(&mut st, &mut rng), "{case}");
            assert_eq!(st.cmds.recorded(), [Command::GoDown], "{case}");
            assert!(!st.cmds.records().contains(&Record::StairMore(false)), "{case}");
            // The first stair decision refreshes the pack while fleeing.
            // Its restored low food would veto descent if the later guard ran.
            assert_eq!(st.borg.tr(BI_ACLW), if fleeing { 120 } else { 1 }, "{case}");
            assert_eq!(st.borg.tr(BI_FOOD), if fleeing { 0 } else { 2 }, "{case}");
        }
    }

    #[test]
    fn caution_checks_preparedness_at_the_avoidance_threshold() {
        use crate::borg_execute::Record;
        use crate::borg_formulas::tests::TestEnv;
        use crate::borg_headers::borg_h::BORG_USES_DYNAMIC_CALCS;
        use crate::borg_headers::borg_trait_h::{BI_ACLW, BI_CDEPTH, BI_FOOD, BI_ISHUNGRY, BI_ISWEAK, BI_LIGHT};
        use crate::test_state::{carry, snapshot, think_before_dungeon, warrior_in_a_room};
        use crate::test_tables::{KIND_CLW, SV_POTION_CLW};

        let patched = !cfg!(feature = "vanilla-angband");
        for (case, danger, refused, blocked, count_runs) in [
            ("prepared at avoidance", 20, false, false, true),
            ("unprepared at avoidance", 20, true, true, false),
            ("unprepared above avoidance", 21, true, false, false),
        ] {
            let mut st = warrior_in_a_room();
            st.core.cfg[BORG_USES_DYNAMIC_CALCS as usize] = 1;
            if refused {
                let mut formulas = TestEnv::new(true);
                assert!(!formulas.load(
                    "Depth Requirement\n[\ndepth(6):condition(1);\n]\n[END FORMULA SECTION]\n"
                ));
                st.formulas = formulas.st.formulas;
                st.formulas_calc = formulas.st.formulas_calc;
            }
            st.item_val.sv_potion_cure_light = i32::from(SV_POTION_CLW);
            let stacks = 12;
            let potions_per_stack = 10;
            for slot in 0..stacks {
                carry(&mut st, slot, KIND_CLW, potions_per_stack, "Cure Light Wounds");
                st.items.items[slot].value = 1000;
            }
            snapshot(&mut st);
            think_before_dungeon(&mut st);
            assert_eq!(st.borg.tr(BI_CDEPTH), 5, "{case}");
            assert!(st.borg.tr(BI_LIGHT) > 0, "{case}");
            assert_eq!((st.borg.tr(BI_ISHUNGRY), st.borg.tr(BI_ISWEAK)), (0, 0), "{case}");
            let carried_potions = st.borg.tr(BI_ACLW);
            assert_eq!(carried_potions, stacks as i32 * i32::from(potions_per_stack), "{case}");
            st.borg.trait_[BI_FOOD as usize] = 2;
            st.borg.trait_[BI_ACLW as usize] = 1;
            st.borg.stair_more = true;
            st.borg.avoidance = 20;
            st.stairs.less.num = 1;
            st.cave.grid_mut(st.borg.c).feat = super::FEAT_MORE as u8;
            let (x, y) = (st.borg.c.x as usize, st.borg.c.y as usize);
            st.danger.fear_region[y / 11][x / 11] = danger;
            assert_eq!(super::borg_danger(&st, st.borg.c, 1, true, false), i32::from(danger), "{case}");
            let mut rng = crate::rng::QuickRng { value: 7 };

            super::borg_caution(&mut st, &mut rng);

            let canceled = patched && blocked;
            assert_eq!(st.cmds.records().contains(&Record::StairMore(false)), canceled, "{case}");
            assert_eq!(st.cmds.recorded().contains(&Command::GoDown), !canceled, "{case}");
            // The restoring notice replaces the sentinel after a completed count.
            assert_eq!(st.borg.tr(BI_ACLW), if patched && count_runs { carried_potions } else { 1 }, "{case}");
        }
    }

    #[test]
    fn caution_keeps_recent_descent_separate_from_a_canceled_dive_request() {
        use crate::borg_execute::{apply_records, Record};
        use crate::borg_headers::borg_h::BORG_USES_DYNAMIC_CALCS;
        use crate::borg_headers::borg_trait_h::BI_FOOD;

        let patched = !cfg!(feature = "vanilla-angband");
        for (case, age, inherited, recent) in [
            ("canceled request, recent descent", 4, true, true),
            ("canceled request, expired descent", 5, true, false),
            ("recent descent without a request", 4, false, true),
        ] {
            let mut st = crate::test_state::warrior_in_a_room();
            st.core.cfg[BORG_USES_DYNAMIC_CALCS as usize] = 1;
            st.borg.trait_[BI_FOOD as usize] = 1;
            st.borg.stair_more = inherited;
            st.borg.time.flee_more = st.borg.time.now - age;
            st.stairs.less.num = 1;
            st.cave.grid_mut(st.borg.c).feat = super::FEAT_MORE as u8;
            let mut rng = crate::rng::QuickRng { value: 7 };

            super::borg_caution(&mut st, &mut rng);

            let canceled = patched && inherited;
            let descends = if patched { recent } else { inherited };
            assert_eq!(st.cmds.records().contains(&Record::StairMore(false)), canceled, "{case}");
            assert_eq!(st.cmds.recorded().contains(&Command::GoDown), descends, "{case}");
            assert_eq!(st.borg.stair_more, inherited, "{case}");
            apply_records(&mut st);
            assert_eq!(st.borg.stair_more, inherited && !canceled, "{case}");
        }
    }

    #[test]
    fn caution_respects_force_descend_for_recent_fleeing_and_inherited_ascent() {
        use crate::borg_headers::borg_h::BORG_USES_DYNAMIC_CALCS;

        let patched = !cfg!(feature = "vanilla-angband");
        for (case, age, inherited, force_descend, ascends) in [
            ("recent flee", 4, false, false, patched),
            ("expired flee", 5, false, false, false),
            ("recent flee with force descend", 4, false, true, false),
            ("inherited ascent", 5, true, false, true),
            ("inherited ascent with force descend", 5, true, true, false),
        ] {
            let mut st = crate::test_state::warrior_in_a_room_with(|game| {
                game.opts[super::OPT_birth_force_descend as usize] = force_descend;
            });
            st.core.cfg[BORG_USES_DYNAMIC_CALCS as usize] = 1;
            st.borg.stair_less = inherited;
            st.borg.time.flee_less = st.borg.time.now - age;
            st.cave.grid_mut(st.borg.c).feat = super::FEAT_LESS as u8;
            let mut rng = crate::rng::QuickRng { value: 7 };

            super::borg_caution(&mut st, &mut rng);

            assert_eq!(st.cmds.recorded().contains(&Command::GoUp), ascends, "{case}");
            assert!(!st.cmds.records().iter().any(|record| {
                matches!(record, crate::borg_execute::Record::StairLess(_))
            }), "{case}");
            assert_eq!(st.borg.stair_less, inherited, "{case}");
        }
    }

    #[test]
    fn caution_requires_matching_terrain_to_take_remembered_stairs() {
        use crate::borg_headers::borg_h::BORG_USES_DYNAMIC_CALCS;
        use crate::headers::list_terrain_h::FEAT_FLOOR;

        for (up, stair_feat, command, note) in [
            (true, super::FEAT_LESS, Command::GoUp, "# Standing on up-stairs"),
            (false, super::FEAT_MORE, Command::GoDown, "# Standing on dn-stairs"),
        ] {
            for feat in [FEAT_FLOOR, stair_feat] {
                let mut st = crate::test_state::warrior_in_a_room();
                st.core.cfg[BORG_USES_DYNAMIC_CALCS as usize] = 1;
                st.borg.stair_less = up;
                st.borg.stair_more = !up;
                let track = if up { &mut st.stairs.less } else { &mut st.stairs.more };
                track.num = 1;
                track.x[0] = st.borg.c.x;
                track.y[0] = st.borg.c.y;
                st.cave.grid_mut(st.borg.c).feat = feat as u8;
                let mut rng = crate::rng::QuickRng { value: 7 };

                let acted = super::borg_caution(&mut st, &mut rng);

                assert!(st.log.pending().iter().any(|entry| entry == note));
                assert_eq!(acted, feat == stair_feat, "{note}, terrain {feat}");
                if feat == stair_feat {
                    assert_eq!(st.cmds.recorded(), [command.clone()]);
                } else {
                    assert!(st.cmds.recorded().is_empty());
                }
            }
        }
    }

    #[test]
    fn caution_prepares_and_descends_only_on_down_stairs() {
        use crate::borg_execute::{apply_records, Record};
        use crate::borg_headers::borg_h::BORG_USES_DYNAMIC_CALCS;
        use crate::borg_headers::borg_magic_h::{HASTE_SELF, RESISTANCE};
        use crate::borg_headers::borg_trait_h::BI_MAXSP;
        use crate::borg_magic::{BorgMagic, BORG_MAGIC_TEST};
        use crate::borg_types::{MenuEntry, Slot, SpellIdx};
        use crate::headers::list_stats_h::STAT_INT;
        use crate::headers::list_terrain_h::{FEAT_FLOOR, FEAT_LESS, FEAT_MORE};
        use crate::headers::list_tvals_h::TV_MAGIC_BOOK;
        use crate::knowledge::{ClassBook, ClassSpell};

        let haste = Command::Cast { book: Slot(0), spell: MenuEntry(0) };
        let resistance = Command::Cast { book: Slot(0), spell: MenuEntry(1) };
        for (case, terrain, mana, fleeing, hasted, resists, expected, prep) in [
            ("haste before resistance at 60 percent mana", FEAT_MORE, 6, false, false, 0, Some(haste), Some((0, 5000))),
            ("resistance with haste and two resists", FEAT_MORE, 6, false, true, 2, Some(resistance), Some((1, 21000))),
            ("three resists suffice when hasted", FEAT_MORE, 6, false, true, 3, Some(Command::GoDown), None),
            ("low mana", FEAT_MORE, 5, false, false, 0, Some(Command::GoDown), None),
            ("fleeing", FEAT_MORE, 6, true, false, 0, Some(Command::GoDown), None),
            ("floor with preparation available", FEAT_FLOOR, 6, false, false, 0, None, None),
            ("up stair with preparation available", FEAT_LESS, 6, false, false, 0, None, None),
        ] {
            let mut st = crate::test_state::warrior_in_a_room_knowing(
                |knowledge| {
                    let class = &mut knowledge.classes[0];
                    class.total_spells = 2;
                    class.books = vec![ClassBook {
                        tval: TV_MAGIC_BOOK as i32,
                        num_spells: 2,
                        spells: (0..2).map(|index| ClassSpell {
                            sidx: SpellIdx(index),
                            realm_stat: Some(STAT_INT as i32),
                            ..ClassSpell::default()
                        }).collect(),
                        ..ClassBook::default()
                    }];
                },
                |game| {
                    game.spell_flags = vec![1; 2];
                    game.spell_chances = crate::game_view::Lazy::known(Some(vec![5; 2]));
                },
            );
            st.core.cfg[BORG_USES_DYNAMIC_CALCS as usize] = 1;
            st.borg.stair_more = true;
            st.borg.goal.fleeing = fleeing;
            st.borg.temp.fast = hasted;
            st.borg.temp.res_fire = resists >= 1;
            st.borg.temp.res_acid = resists >= 2;
            st.borg.temp.res_elec = resists >= 3;
            st.borg.trait_[super::BI_CURSP as usize] = mana;
            st.borg.trait_[BI_MAXSP as usize] = 10;
            st.cave.grid_mut(st.borg.c).feat = terrain as u8;
            st.borg.book_idx[0] = 0;
            st.magic.magics = [(c"Haste Self", HASTE_SELF), (c"Resistance", RESISTANCE)]
                .into_iter().enumerate()
                .map(|(index, (name, spell_enum))| BorgMagic {
                    name,
                    spell_enum,
                    book_offset: index as i32,
                    status: BORG_MAGIC_TEST,
                    power: 1,
                    ..BorgMagic::default()
                }).collect();
            let mut rng = crate::rng::QuickRng { value: 7 };

            let acted = super::borg_caution(&mut st, &mut rng);
            assert_eq!(acted, expected.is_some(), "{case}");
            assert_eq!(st.cmds.recorded(), expected.as_slice(), "{case}");
            let prep_records: Vec<_> = st.cmds.records().into_iter()
                .filter(|record| matches!(record, Record::SpellCast(_) | Record::NoRestPrep(_)))
                .collect();
            assert_eq!(st.borg.no_rest_prep, 0, "{case}");
            if let Some((spell, turns)) = prep {
                assert_eq!(prep_records, [Record::SpellCast(spell), Record::NoRestPrep(turns)], "{case}");
            } else {
                assert!(prep_records.is_empty(), "{case}");
            }
            apply_records(&mut st);
            if expected.is_none() {
                assert!(st.borg.stair_more, "{case}: inherited descent request was cleared");
            }
            assert_eq!(st.borg.no_rest_prep, prep.map_or(0, |(_, turns)| turns), "{case}");
        }
    }

    fn fleeing_with_recall_scroll(recalling: i32) -> crate::state::BorgState {
        use crate::borg_headers::borg_h::BORG_USES_DYNAMIC_CALCS;
        use crate::test_state::{carry, snapshot, think_before_dungeon, warrior_in_a_room};
        use crate::test_tables::{KIND_RATION, KIND_RECALL, SV_FOOD_RATION, SV_SCROLL_RECALL};

        let mut st = warrior_in_a_room();
        st.core.cfg[BORG_USES_DYNAMIC_CALCS as usize] = 1;
        st.item_val.sv_food_ration = i32::from(SV_FOOD_RATION);
        st.item_val.sv_scroll_word_of_recall = i32::from(SV_SCROLL_RECALL);
        carry(&mut st, 0, KIND_RATION, 5, "5 Rations of Food");
        carry(&mut st, 1, KIND_RECALL, 1, "a Scroll of Word of Recall");
        snapshot(&mut st);
        think_before_dungeon(&mut st);
        st.borg.goal.fleeing = true;
        st.borg.goal.recalling = recalling;
        st.borg.ready_morgoth = 0;
        st.borg.stair_less = recalling != 0;
        st
    }

    fn assert_stair_recall_case(
        terrain: u8,
        recalling: i32,
        commands: &[Command],
        records: &[crate::borg_execute::Record],
        next_descent: bool,
    ) {
        let mut st = fleeing_with_recall_scroll(recalling);
        st.cave.grid_mut(st.borg.c).feat = terrain;
        let mut rng = crate::rng::QuickRng { value: 7 };

        assert!(super::borg_caution(&mut st, &mut rng));
        assert_eq!(st.cmds.recorded(), commands);
        assert_eq!(st.cmds.records(), records);
        assert_eq!((st.borg.stair_less, st.borg.stair_more), (recalling != 0, false));
        crate::borg_execute::apply_records(&mut st);
        assert_eq!((st.borg.stair_less, st.borg.stair_more), (true, next_descent));
        assert_eq!(st.borg.goal.recalling, recalling);
    }

    #[test]
    fn caution_uses_up_stair_before_starting_recall() {
        use crate::borg_execute::Record;
        use crate::headers::list_terrain_h::FEAT_LESS;

        assert_stair_recall_case(
            FEAT_LESS as u8,
            0,
            &[Command::GoUp],
            &[Record::StairLess(true), Record::StairMore(true)],
            true,
        );
    }

    #[test]
    fn caution_starts_recall_without_known_stairs() {
        use crate::borg_execute::Record;
        use crate::borg_goal::GoalChange;
        use crate::borg_types::Slot;
        use crate::headers::list_terrain_h::FEAT_FLOOR;

        assert_stair_recall_case(
            FEAT_FLOOR as u8,
            0,
            &[Command::Escape, Command::Escape, Command::Read(Slot(1)), Command::Escape],
            &[Record::StairLess(true), Record::StairMore(true), Record::Goal(GoalChange::ClearShop)],
            true,
        );
    }

    #[test]
    fn caution_rests_for_pending_recall_before_using_up_stair() {
        use crate::borg_execute::Record;
        use crate::headers::list_terrain_h::FEAT_LESS;

        let records = if cfg!(feature = "vanilla-angband") {
            &[Record::ForgetMultiplierKill][..]
        } else {
            &[]
        };
        assert_stair_recall_case(FEAT_LESS as u8, 1000, &[Command::RestTurns(500)], records, false);
    }

    fn remember_up_stair(
        st: &mut crate::state::BorgState,
        distance: i32,
    ) -> crate::headers::z_type_h::loc {
        let stair = crate::headers::z_type_h::loc {
            x: st.borg.c.x + distance,
            y: st.borg.c.y,
        };
        st.stairs.less.num = 1;
        st.stairs.less.x[0] = stair.x;
        st.stairs.less.y[0] = stair.y;
        st.cave.grid_mut(stair).feat = super::FEAT_LESS as u8;
        stair
    }

    #[test]
    fn pending_poison_can_make_starting_recall_unsurvivable() {
        use crate::borg_types::Slot;
        use crate::borg_headers::borg_trait_h::{BI_CURHP, BI_ISPOISONED, BI_RPOIS};

        for hp in [34, 35] {
            let mut st = fleeing_with_recall_scroll(0);
            st.borg.trait_[BI_CURHP as usize] = hp;
            st.borg.trait_[BI_ISPOISONED as usize] = 1;
            st.borg.trait_[BI_RPOIS as usize] = 1;
            let mut rng = crate::rng::QuickRng { value: 7 };
            super::borg_caution(&mut st, &mut rng);
            assert_eq!(
                st.cmds.recorded().contains(&Command::Read(Slot(1))),
                hp == 35 || !cfg!(feature = "pborg-policy"),
                "HP {hp}, commands {:?}", st.cmds.recorded(),
            );
        }
    }

    #[test]
    fn fleeing_keeps_a_ranged_opportunity_before_recall() {
        use crate::borg_headers::borg_trait_h::{BI_AMMO_POWER, BI_AMMO_TVAL, BI_SHOTS};
        use crate::borg_types::{RaceIdx, Slot};
        use crate::headers::list_tvals_h::TV_ARROW;

        for (scary, compatible_ammo, damage_bonus) in
            [(false, true, 0), (true, true, 0), (false, false, 0), (false, true, -2)]
        {
            let mut st = fleeing_with_recall_scroll(0);
            st.borg.mon.scary = scary;
            let target = super::loc { x: st.borg.c.x + 4, y: st.borg.c.y };
            crate::test_state::add_monster(
                &mut st, RaceIdx(crate::test_tables::CAVE_SPIDER), target.x, target.y, 7, true,
            );
            st.cave.grid_mut(target).info |= crate::borg_cave_view::BORG_VIEW;
            let bow = (crate::borg_item::inven_wield() + 1) as usize;
            let quiver = crate::borg_item::quiver_start() as usize;
            st.items.items[bow].iqty = 1;
            st.items.items[quiver].iqty = 1;
            st.items.items[quiver].tval = TV_ARROW as u8;
            st.items.items[quiver].dd = 1;
            st.items.items[quiver].ds = 4;
            st.items.items[quiver].value = 1;
            st.items.items[quiver].to_d = damage_bonus;
            st.borg.trait_[BI_AMMO_TVAL as usize] = if compatible_ammo { TV_ARROW as i32 } else { 0 };
            st.borg.trait_[BI_AMMO_POWER as usize] = 2;
            st.borg.trait_[BI_SHOTS as usize] = 1;

            let mut rng = crate::rng::QuickRng { value: 7 };
            super::borg_caution(&mut st, &mut rng);
            assert_eq!(
                st.cmds.recorded().contains(&Command::Read(Slot(1))),
                !compatible_ammo || damage_bonus < 0 || !cfg!(feature = "pborg-policy"),
                "scary {scary}, compatible ammo {compatible_ammo}, bonus {damage_bonus}, commands {:?}",
                st.cmds.recorded(),
            );
        }
    }

    #[test]
    fn down_flight_probe_uses_the_donor_gate_order() {
        use crate::borg_headers::borg_trait_h::{BI_CDEPTH, BI_FOOD, BI_LIGHT};
        use super::FEAT_MORE;

        let mut st = fleeing_with_recall_scroll(0);
        let c = st.borg.c;
        st.stairs.more.num = 1;
        st.stairs.more.x[0] = c.x;
        st.stairs.more.y[0] = c.y;
        st.cave.grid_mut(c).feat = FEAT_MORE as u8;
        st.borg.trait_[BI_CDEPTH as usize] = 1;
        st.borg.trait_[BI_LIGHT as usize] = 1;
        st.borg.trait_[BI_FOOD as usize] = 0;
        assert!(super::reachable_flight_stair(&mut st), "without a known up stair");
        st.borg.goal.recalling = 1000;
        assert!(!super::reachable_flight_stair(&mut st), "ordinary pending Recall on DL1");
        st.borg.mon.scary = true;
        assert!(super::reachable_flight_stair(&mut st), "scary both-stairs flow bypasses Recall");
        st.borg.trait_[BI_LIGHT as usize] = 0;
        assert!(!super::reachable_flight_stair(&mut st), "dungeon light comes first");
        st.borg.trait_[BI_CDEPTH as usize] = 0;
        assert!(super::reachable_flight_stair(&mut st), "town does not require light");
        st.borg.mon.scary = false;
        st.borg.goal.recalling = 0;
        st.borg.trait_[BI_CDEPTH as usize] = 2;
        st.borg.trait_[BI_LIGHT as usize] = 1;
        let up = remember_up_stair(&mut st, 4);
        st.cave.grid_mut(up).kill = 1;
        assert!(!super::reachable_flight_stair(&mut st), "a known up stair enables food gating");
        st.stairs.less.num = 0;
        st.borg.goal.recalling = 1000;
        assert_eq!(super::reachable_flight_stair(&mut st), cfg!(feature = "pborg-policy"));
    }

    #[test]
    fn distant_up_stair_defers_fresh_recall_only_when_reachable() {
        use crate::borg_types::Slot;
        use crate::headers::list_terrain_h::FEAT_PERM;

        for reachable in [false, true] {
            let mut st = fleeing_with_recall_scroll(0);
            let stair = remember_up_stair(&mut st, 4);
            if !reachable {
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        if dx != 0 || dy != 0 {
                            st.cave.grid_mut(super::loc { x: stair.x + dx, y: stair.y + dy }).feat =
                                FEAT_PERM as u8;
                        }
                    }
                }
            }
            let costs = st.flow.data_flow.clone();
            let mut rng = crate::rng::QuickRng { value: 7 };
            super::borg_caution(&mut st, &mut rng);

            assert_eq!(
                st.cmds.recorded().contains(&Command::Read(Slot(1))),
                !reachable || !cfg!(feature = "pborg-policy"),
                "reachable {reachable}",
            );
            assert_eq!(st.flow.data_flow, costs);
            assert_eq!(st.borg.goal.recalling, 0);
        }
    }

    #[test]
    fn caution_flows_to_reachable_up_stair_before_starting_recall() {
        use crate::borg_execute::{apply_records, Record};
        use crate::borg_types::{Dir, RaceIdx};
        use crate::headers::{list_terrain_h::FEAT_PERM, z_type_h::loc};
        use crate::test_state::add_monster;
        use crate::test_tables::CAVE_SPIDER;

        let mut st = fleeing_with_recall_scroll(0);
        let stair = remember_up_stair(&mut st, 2);
        let step = loc { x: stair.x - 1, y: stair.y };
        for y in [step.y - 1, step.y + 1] {
            st.cave.grid_mut(loc { x: step.x, y }).feat = FEAT_PERM as u8;
        }
        // The monster is off the route. Desperate spread must leave its grid
        // unreachable even though the next move and the stair remain safe.
        let monster = loc { x: stair.x, y: stair.y + 1 };
        add_monster(&mut st, RaceIdx(CAVE_SPIDER), monster.x, monster.y, 7, false);
        let mut rng = crate::rng::QuickRng { value: 7 };
        st.borg.time.now = 2000;

        assert!(super::borg_caution(&mut st, &mut rng));
        assert_eq!(st.cmds.recorded(), [Command::Move(Dir(6))]);
        assert_eq!(st.flow.data_flow[stair.y as usize][stair.x as usize], 0);
        assert_eq!(st.flow.data_flow[step.y as usize][step.x as usize], 1);
        assert_eq!(st.flow.data_flow[st.borg.c.y as usize][st.borg.c.x as usize], 2);
        assert_eq!(st.flow.data_flow[monster.y as usize][monster.x as usize], 255);
        assert_eq!(st.borg.goal.type_0, super::GOAL_FLEE as i16);
        assert_eq!(st.borg.goal.g, step);
        let flee_less = if cfg!(feature = "vanilla-angband") { 0 } else { 2000 };
        assert_eq!(st.borg.time.flee_less, flee_less);
        assert!(!st.borg.status.desperate);
        assert_eq!(
            st.cmds.records(),
            [Record::StairLess(true), Record::StairMore(true), Record::InShop(false)],
        );
        assert!(!st.borg.stair_less);
        apply_records(&mut st);
        assert!(st.borg.stair_less && st.borg.stair_more);
        assert_eq!(st.borg.goal.recalling, 0);
    }

    #[test]
    fn caution_starts_recall_when_known_up_stair_is_unreachable() {
        use crate::borg_execute::{apply_records, Record};
        use crate::borg_goal::GoalChange;
        use crate::borg_types::Slot;
        use crate::headers::{list_terrain_h::FEAT_PERM, z_type_h::loc};

        let mut st = fleeing_with_recall_scroll(0);
        let stair = remember_up_stair(&mut st, 2);
        // Keep the known stair close enough to try, but isolate its tile.
        for y in stair.y - 1..=stair.y + 1 {
            for x in stair.x - 1..=stair.x + 1 {
                if (loc { x, y }) == stair {
                    continue;
                }
                st.cave.grid_mut(loc { x, y }).feat = FEAT_PERM as u8;
            }
        }
        let costs_before = st.flow.data_flow.clone();
        let kind_before = st.borg.goal.type_0;
        let target_before = st.borg.goal.g;
        let mut rng = crate::rng::QuickRng { value: 7 };
        st.borg.time.now = 2000;

        assert!(super::borg_caution(&mut st, &mut rng));
        assert_eq!(st.cmds.recorded(), [Command::Escape, Command::Escape, Command::Read(Slot(1)), Command::Escape]);
        assert_eq!(st.flow.data_flow, costs_before);
        assert_eq!((st.borg.goal.type_0, st.borg.goal.g), (kind_before, target_before));
        assert_eq!(st.borg.time.flee_less, 0);
        assert!(!st.borg.status.desperate);
        assert_eq!(
            st.cmds.records(),
            [Record::StairLess(true), Record::StairMore(true), Record::Goal(GoalChange::ClearShop)],
        );
        assert!(!st.borg.stair_less);
        apply_records(&mut st);
        assert!(st.borg.stair_less && st.borg.stair_more);
        assert_eq!(st.borg.goal.recalling, 0);
    }

    #[test]
    fn caution_stair_scan_keeps_the_donor_distance_and_skips_occupied_stairs() {
        use crate::borg_types::RaceIdx;
        use crate::headers::z_type_h::loc;
        use crate::test_state::{add_monster, warrior_in_a_room};
        use crate::test_tables::CAVE_SPIDER;

        let mut st = warrior_in_a_room();
        let loc { x, y } = st.borg.c;
        let distances = [4, 2, 1, 6];
        st.stairs.less.num = distances.len() as i16;
        for (i, distance) in distances.into_iter().enumerate() {
            st.stairs.less.x[i] = x + distance;
            st.stairs.less.y[i] = y;
            st.cave.grid_mut(loc { x: x + distance, y }).feat = super::FEAT_LESS as u8;
        }
        for distance in [1, 6] {
            add_monster(&mut st, RaceIdx(CAVE_SPIDER), x + distance, y, 7, false);
        }

        let expected = if cfg!(feature = "vanilla-angband") { 4 } else { 2 };
        assert_eq!(super::nearest_free_stair(&st.borg, &st.cave, &st.stairs, true), expected);
    }

    #[test]
    fn pending_recall_restricts_town_and_dl1_in_all_profiles() {
        let mut st = crate::test_state::warrior_in_a_room();
        for depth in [0, 1, 2, 5] {
            st.borg.trait_[super::BI_CDEPTH as usize] = depth;
            for recalling in [0, 1000] {
                st.borg.goal.recall_in(recalling);
                assert_eq!(
                    super::recall_restricts(&st.borg),
                    recalling != 0 && (depth <= 1 || !cfg!(feature = "pborg-policy")),
                    "depth {depth}, countdown {recalling}",
                );
            }
        }
    }

    #[test]
    fn caution_preserves_dive_intent_at_the_recall_boundary() {
        use crate::borg_execute::Record;
        use crate::borg_headers::borg_trait_h::BI_ISHUNGRY;

        for (depth, recalling) in [(1, 0), (1, 1000), (2, 0), (2, 1000)] {
            let mut st = crate::test_state::warrior_in_a_room_with(|game| {
                game.notice.as_mut().unwrap().depth = depth;
            });
            // Hunger skips recall rest. With no up stair, it permits the dive.
            st.borg.trait_[BI_ISHUNGRY as usize] = 1;
            st.borg.stair_more = true;
            st.borg.goal.recalling = recalling;
            st.cave.grid_mut(st.borg.c).feat = super::FEAT_MORE as u8;
            let mut rng = crate::rng::QuickRng { value: 7 };

            super::borg_caution(&mut st, &mut rng);
            assert_eq!(
                st.cmds.recorded().contains(&Command::GoDown),
                recalling == 0 || (depth == 2 && cfg!(feature = "pborg-policy")),
                "depth {depth}, countdown {recalling}",
            );
            assert!(!st.cmds.records().contains(&Record::StairMore(false)));
            assert_eq!(st.borg.goal.recalling, recalling);
        }
    }

    #[test]
    fn caution_lets_an_unhurt_warrior_in_an_empty_room_go_on() {
        let mut st = crate::test_state::warrior_in_a_room();
        let mut rng = crate::rng::QuickRng { value: 1 };
        // Caution's own checks read the traits the dungeon think computes
        // first (dungeon_notice).
        crate::borg_trait::borg_notice(&mut st, true);
        assert!(!super::borg_caution(&mut st, &mut rng));
        assert!(st.cmds.recorded().is_empty());
    }

    /// The test Warrior's maximum hit points (unhurt).
    fn full() -> i16 {
        crate::test_state::level_view().notice.unwrap().mhp
    }

    /// Caution on the test Warrior with `chp` hit points and the given
    /// monsters (race, x, y, hit points, awake): whether it acted, and how.
    fn test_caution(chp: i16, monsters: &[(u16, i32, i32, i16, bool)]) -> (bool, Vec<Command>, Vec<String>) {
        let mut st = crate::test_state::warrior_in_a_room();
        st.game.notice.as_mut().unwrap().chp = chp;
        for &(r, x, y, hp, awake) in monsters {
            crate::test_state::add_monster(&mut st, crate::borg_types::RaceIdx(r), x, y, hp, awake);
        }
        let mut rng = crate::rng::QuickRng { value: 1 };
        crate::borg_trait::borg_notice(&mut st, true);
        st.borg.avoidance = chp;
        let acted = super::borg_caution(&mut st, &mut rng);
        (acted, st.cmds.recorded(), st.log.pending())
    }

    /// Caution while waiting for Word of Recall (patched carry 0151, the
    /// official Angband commit `f514618`; the C fixture is
    /// `tools/recall-rest-scenario.c` in patched-borg-c): a safe, fed
    /// Warrior on dungeon level 5 with five rations, Recall active, given
    /// a timed effect, whether it is fleeing, whether it is wounded with
    /// a cure available, and the monsters beside it. Returns the commands.
    fn recall_wait(
        timed: Option<usize>,
        fleeing: bool,
        wounded_with_cure: bool,
        monsters: &[(u16, i32, i32, i16, bool)],
    ) -> Vec<Command> {
        use crate::test_tables::{KIND_CLW, KIND_RATION, SV_POTION_CLW};
        let mut st = crate::test_state::warrior_in_a_room_with(|v| {
            if let Some(t) = timed {
                v.timed[t] = 10;
            }
            if wounded_with_cure {
                v.notice.as_mut().unwrap().chp = 1;
            }
        });
        // The item tables are read from the game in play (`borg_init_item_val`);
        // here the one sval the food count needs is set by hand.
        st.item_val.sv_food_ration = i32::from(crate::test_tables::SV_FOOD_RATION);
        crate::test_state::carry(&mut st, 0, KIND_RATION, 5, "5 Rations of Food");
        if wounded_with_cure {
            st.item_val.sv_potion_cure_light = i32::from(SV_POTION_CLW);
            crate::test_state::carry(&mut st, 1, KIND_CLW, 3, "3 Potions of Cure Light Wounds");
        }
        for &(r, x, y, hp, awake) in monsters {
            crate::test_state::add_monster(&mut st, crate::borg_types::RaceIdx(r), x, y, hp, awake);
        }
        crate::test_state::snapshot(&mut st);
        crate::test_state::think_before_dungeon(&mut st);
        st.borg.goal.recalling = 1000;
        st.borg.goal.fleeing = fleeing;
        st.borg.avoidance = st.game.notice().chp;
        let mut rng = crate::rng::QuickRng { value: 1 };
        super::borg_caution(&mut st, &mut rng);
        st.cmds.recorded()
    }

    #[test]
    fn pending_recall_at_dl2_uses_a_cure_for_an_unanswerable_horde() {
        use crate::borg_headers::borg_trait_h::{BI_CDEPTH, BI_CURHP, BI_MAXHP};
        use crate::borg_types::{RaceIdx, Slot};
        use crate::test_state::{add_monster, carry, warrior_in_a_room};
        use crate::test_tables::{CAVE_SPIDER, KIND_CLW, SV_POTION_CLW};

        let positions = [(1, 0), (0, 1), (-1, 0), (0, -1), (2, 0), (0, 2), (-2, 0)];
        for (recalling, count, danger) in [(0, 7, 81), (1000, 6, 81), (1000, 7, 80), (1000, 7, 81)] {
            let mut st = warrior_in_a_room();
            st.borg.trait_[BI_CDEPTH as usize] = 2;
            st.borg.trait_[BI_CURHP as usize] = 40;
            st.borg.trait_[BI_MAXHP as usize] = 100;
            st.borg.avoidance = 40;
            st.borg.goal.recalling = recalling;
            st.item_val.sv_potion_cure_light = i32::from(SV_POTION_CLW);
            carry(&mut st, 0, KIND_CLW, 1, "a Potion of Cure Light Wounds");
            let c = st.borg.c;
            for &(dx, dy) in &positions[..count] {
                add_monster(&mut st, RaceIdx(CAVE_SPIDER), c.x + dx, c.y + dy, 7, true);
            }
            let mut rng = crate::rng::QuickRng { value: 7 };
            let expected = recalling != 0 && danger == 81 && (count == 7 || !cfg!(feature = "pborg-policy"));
            let recovery = super::recall_recovery(
                danger, st.borg.avoidance, st.borg.goal.recalling != 0,
                super::recall_restricts(&st.borg),
                || crate::borg_fight_attack::recall_horde_needs_recovery(&mut st, &rng),
            );
            let acted = recovery.is_some_and(|horde| super::buy_time_for_recall(&st, &mut rng, horde));
            assert_eq!(acted, expected);
            assert_eq!(st.cmds.recorded().contains(&Command::Quaff(Slot(0))), expected);
        }
    }

    #[test]
    fn recall_recovery_thresholds_match_the_frozen_profile() {
        for (name, value) in [
            ("caution_recall_rest_turns", super::RECALL_REST_TURNS),
            ("caution_recall_danger_multiplier", super::RECALL_DANGER_MULTIPLIER),
            ("caution_recall_cure_loss", super::RECALL_CURE_LOSS),
            ("caution_recall_cure_min_loss_percent", super::RECALL_CURE_MIN_LOSS_PERCENT),
            ("caution_recall_heal_loss", super::RECALL_HEAL_LOSS),
            ("caution_recall_phase_tolerance", super::RECALL_PHASE_TOLERANCE),
        ] {
            crate::test_state::assert_frozen_setting(name, value);
        }
    }

    #[test]
    fn recall_policy_call_sites_use_the_depth_switch() {
        // Count the policy gates. Raw Recall checks for timer lifecycle and
        // recovery entry remain separate from this switch.
        let token = concat!("recall_", "restricts(");
        for (source, calls) in [
            (include_str!("borg_caution.rs"), 4), // declaration plus three calls
            (include_str!("borg_flow_stairs.rs"), 1),
            (include_str!("borg_escape.rs"), 1),
            (include_str!("borg_fight_attack.rs"), 1),
            (include_str!("borg_think_dungeon/borg_think_dungeon_checks_then.rs"), 2),
        ] {
            assert_eq!(source.split("#[cfg(test)]").next().unwrap().matches(token).count(), calls);
        }
    }

    #[test]
    fn recall_wait_rests_only_when_not_poisoned_or_cut() {
        use crate::headers::list_player_timed_h::{TMD_CUT, TMD_POISONED};
        let rest = [Command::RestTurns(500)];
        assert_eq!(recall_wait(None, false, false, &[]), rest);
        assert_eq!(recall_wait(None, true, false, &[]), rest);
        // The unmodified vanilla build still follows the upstream donor.
        let stock = cfg!(feature = "vanilla-angband") && !cfg!(feature = "pborg-policy");
        for t in [TMD_POISONED as usize, TMD_CUT as usize] {
            for fleeing in [false, true] {
                let commands = recall_wait(Some(t), fleeing, false, &[]);
                assert_eq!(commands.contains(&rest[0]), stock, "timed {t} fleeing {fleeing}");
            }
        }
    }

    #[test]
    fn recall_wait_retries_healing_while_fleeing() {
        use crate::borg_types::Slot;
        use crate::headers::list_player_timed_h::TMD_POISONED;

        let commands = recall_wait(Some(TMD_POISONED as usize), true, true, &[]);
        if cfg!(feature = "vanilla-angband") && !cfg!(feature = "pborg-policy") {
            assert_eq!(commands, [Command::RestTurns(500)]);
        } else {
            assert!(commands.contains(&Command::Quaff(Slot(1))), "{commands:?}");
        }
    }

    #[test]
    fn recall_wait_with_a_monster_beside_the_borg_does_not_rest() {
        // Control, unchanged by the carry: `borg_check_rest` refuses a rest
        // with a monster adjacent, poisoned or not.
        use crate::headers::list_player_timed_h::TMD_POISONED;
        use crate::test_tables::FLOATING_EYE as E;
        let rest = vec![Command::RestTurns(500)];
        for t in [None, Some(TMD_POISONED as usize)] {
            assert_ne!(recall_wait(t, true, false, &[(E, 51, 30, 11, true)]), rest);
        }
    }

    #[test]
    fn caution_with_bullroarer_beside_the_borg() {
        // His danger (88, full damage) is below the avoidance of an unhurt
        // Borg; hurt, the Borg has no escape to use (no scrolls, no
        // spells), and a step away does not leave the reach of a monster
        // this fast: caution lets the fight go on.
        use crate::test_tables::BULLROARER_THE_HOBBIT as B;
        for chp in [full(), 30] {
            let (acted, cmds, _) = test_caution(chp, &[(B, 51, 30, 60, true)]);
            assert_eq!((acted, cmds), (false, vec![]));
        }
    }

    #[test]
    fn caution_with_a_floating_eye_beside_the_borg() {
        // Its gaze (danger 200) is above the avoidance, and the eye never
        // moves: the Borg backs up to a grid out of its reach, north-west.
        // (vanilla-angband: the stock scan keeps the flag of the first grid
        // next to the eye and skips every later grid, so caution does not
        // act (#497).)
        use crate::test_tables::FLOATING_EYE as E;
        for chp in [full(), 30] {
            let (acted, cmds, notes) = test_caution(chp, &[(E, 51, 30, 11, true)]);
            if cfg!(feature = "vanilla-angband") {
                assert_eq!((acted, cmds), (false, vec![]));
                continue;
            }
            assert_eq!((acted, cmds), (true, vec![Command::Move(crate::borg_types::Dir(7))]));
            assert_eq!(notes.last().map(String::as_str), Some("# Backing up to 49,29 (200 > 0)"));
        }
    }
}

// The parts of this module (Track O2, O14).
mod borg_caution_heal;
mod borg_caution_recall;
#[allow(unused_imports)]
pub use borg_caution_heal::*;
mod borg_caution_retreat;
#[allow(unused_imports)]
pub use borg_caution_retreat::*;
