//! Persist base-master stacks, not transient actor handles or runtime form IDs.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_STACKS: usize = 256;
pub const MAX_COUNT: u32 = 1_000_000;
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MerchantStock {
    pub caps: u32,
    // Strategic water cargo is already saved in Party.cargo. Only the excess
    // belongs to the personal merchant inventory.
    pub water_extra: u32,
    pub goods: BTreeMap<u32, u32>,
    // None = older/non-military stock. Some(empty) = issued, but no verified gear.
    // Zero counts retain the item identity after loss; no re-issue on stream-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve: Option<BTreeMap<u32, u32>>,
}
impl MerchantStock {
    pub fn valid(&self) -> bool {
        self.caps <= MAX_COUNT
            && self.water_extra <= MAX_COUNT
            && self.goods.len() <= MAX_STACKS
            && self.reserve.as_ref().is_none_or(|r| {
                r.len() <= 3
                    && r.iter().all(|(&id, &qty)| {
                        (1..=0xffffff).contains(&id)
                            && id != 0xf
                            && qty <= 32
                            && !self.goods.contains_key(&id)
                    })
            })
            && self.goods.iter().all(|(&id, &qty)| {
                (1..=0xffffff).contains(&id) && id != 0xf && (1..=MAX_COUNT).contains(&qty)
            })
    }
}
