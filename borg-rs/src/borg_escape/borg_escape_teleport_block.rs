//! The pinned PBorg anti-teleport message and equipment rules (GPL-2.0).

use crate::borg::Borg;
use crate::borg_headers::borg_trait_h::BI_CRSNOTEL;
use crate::borg_io::{borg_note, NoteLog};
use crate::borg_item::{inven_feet, inven_wield, BorgItem};
use crate::borg_types::ArtIdx;

#[derive(Clone, Debug, Eq, PartialEq)]
struct WornIdentity {
    slot: usize,
    kind: u32,
    artifact: ArtIdx,
    weight: i16,
}

impl WornIdentity {
    fn at(items: &[BorgItem], slot: usize) -> Option<Self> {
        let item = items.get(slot).filter(|item| item.iqty != 0)?;
        Some(Self {
            slot,
            kind: item.kind,
            artifact: item.art_idx,
            weight: item.weight,
        })
    }
}

/// A curse inferred from the last teleport message and the equipment then worn.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TeleportBlock {
    item: Option<String>,
    watched: Vec<WornIdentity>,
}

impl TeleportBlock {
    fn holds(&self, items: &[BorgItem]) -> bool {
        self.watched
            .iter()
            .all(|identity| WornIdentity::at(items, identity.slot).as_ref() == Some(identity))
    }
}

pub(crate) fn teleport_blocked(borg: &Borg, items: &[BorgItem]) -> bool {
    cfg!(feature = "pborg-policy")
        && (borg.tr(BI_CRSNOTEL) != 0
            || borg
                .teleport_block
                .as_ref()
                .is_some_and(|block| block.holds(items)))
}

pub(crate) fn forget_replaced_teleport_curse(borg: &mut Borg, items: &[BorgItem], log: &NoteLog) {
    if cfg!(feature = "pborg-policy")
        && borg.tr(BI_CRSNOTEL) == 0
        && borg
            .teleport_block
            .as_ref()
            .is_some_and(|block| !block.holds(items))
    {
        borg.teleport_block = None;
        borg_note(log, "# Teleport block lifted: the equipment changed");
    }
}

pub(crate) fn observe_teleport_message(
    current: &mut Option<TeleportBlock>,
    items: &[BorgItem],
    msg: &[u8],
    no_teleport_square: impl FnOnce() -> bool,
    log: &NoteLog,
) {
    if !cfg!(feature = "pborg-policy") {
        return;
    }
    let text = String::from_utf8_lossy(msg);
    let text = text.trim_end();
    if text == "The anti-teleportation curse is removed!" {
        if current.take().is_some() {
            borg_note(
                log,
                "# Teleport block lifted: the anti-teleportation curse is removed",
            );
        }
        return;
    }
    let name = text
        .strip_prefix("Your ")
        .and_then(|rest| rest.strip_suffix(" prevents you teleporting."));
    if name.is_none()
        && (text != "Teleportation forbidden!" || no_teleport_square() || current.is_some())
    {
        return;
    }

    let mut worn: Vec<_> = (inven_wield() as usize..=inven_feet() as usize)
        .filter_map(|slot| WornIdentity::at(items, slot))
        .collect();
    if let Some(name) = name {
        let mut named = worn.iter().filter(|identity| {
            let bytes: Vec<u8> = items[identity.slot]
                .desc
                .iter()
                .take_while(|&&c| c != 0)
                .map(|&c| c as u8)
                .collect();
            String::from_utf8_lossy(&bytes).contains(name)
        });
        if let Some(only) = named.next() {
            if named.next().is_none() {
                worn = vec![only.clone()];
            }
        }
    }
    let block = TeleportBlock {
        item: name.map(str::to_owned),
        watched: worn,
    };
    if current.as_ref() != Some(&block) {
        let on = name.map_or(String::new(), |item| format!(" on {item}"));
        borg_note(
            log,
            &format!("# Teleport blocked (anti-teleportation{on}): no phase/teleport"),
        );
    }
    *current = Some(block);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_state::{carry, warrior_in_a_room};
    use crate::test_tables::KIND_RATION;

    #[test]
    fn curse_blocks_the_phase_scroll_but_leaves_recall_available() {
        use crate::borg_execute::Command;
        use crate::borg_types::Slot;
        use crate::test_tables::{KIND_PHASE, KIND_RECALL, SV_SCROLL_PHASE, SV_SCROLL_RECALL};

        let mut st = warrior_in_a_room();
        st.item_val.sv_scroll_phase_door = i32::from(SV_SCROLL_PHASE);
        st.item_val.sv_scroll_word_of_recall = i32::from(SV_SCROLL_RECALL);
        carry(&mut st, 0, KIND_PHASE, 1, "a Scroll of Phase Door");
        carry(&mut st, 1, KIND_RECALL, 1, "a Scroll of Word of Recall");
        st.borg.trait_[BI_CRSNOTEL as usize] = 1;

        let read = crate::borg_item_use::borg_read_scroll;
        assert_eq!(
            read(&st, i32::from(SV_SCROLL_PHASE)),
            !cfg!(feature = "pborg-policy")
        );
        assert!(read(&st, i32::from(SV_SCROLL_RECALL)));
        assert_eq!(
            st.cmds.recorded().contains(&Command::Read(Slot(0))),
            !cfg!(feature = "pborg-policy")
        );
        assert!(st.cmds.recorded().contains(&Command::Read(Slot(1))));
    }

    #[test]
    fn named_block_tracks_only_its_worn_item_and_ignores_rune_learning() {
        let mut st = warrior_in_a_room();
        let first = inven_wield() as usize;
        carry(&mut st, first, KIND_RATION, 1, "a Cloak");
        carry(&mut st, first + 1, KIND_RATION, 1, "a Hat");
        crate::borg_messages::borg_parse(&mut st, Some(b"Your Cloak prevents you teleporting."));
        crate::borg_messages::borg_parse(&mut st, None);
        assert_eq!(
            teleport_blocked(&st.borg, &st.items.items),
            cfg!(feature = "pborg-policy")
        );
        st.items.items[first].ident = true;
        st.items.items[first + 1].iqty = 0;
        assert_eq!(
            teleport_blocked(&st.borg, &st.items.items),
            cfg!(feature = "pborg-policy")
        );
        st.items.items[first].weight += 1;
        forget_replaced_teleport_curse(&mut st.borg, &st.items.items, &st.log);
        assert!(st.borg.teleport_block.is_none());
    }

    #[test]
    fn forbidden_grid_does_not_teach_a_curse_and_removal_clears_one() {
        let mut st = warrior_in_a_room();
        let msg = b"Teleportation forbidden!";
        observe_teleport_message(
            &mut st.borg.teleport_block,
            &st.items.items,
            msg,
            || true,
            &st.log,
        );
        assert!(st.borg.teleport_block.is_none());
        observe_teleport_message(
            &mut st.borg.teleport_block,
            &st.items.items,
            msg,
            || false,
            &st.log,
        );
        assert_eq!(
            st.borg.teleport_block.is_some(),
            cfg!(feature = "pborg-policy")
        );
        observe_teleport_message(
            &mut st.borg.teleport_block,
            &st.items.items,
            b"The anti-teleportation curse is removed!",
            || false,
            &st.log,
        );
        assert!(st.borg.teleport_block.is_none());
    }
}
