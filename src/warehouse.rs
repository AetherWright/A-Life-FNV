//! Persist plugin-origin stacks, not transient actor handles or runtime form IDs.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// JSON map key with an origin plugin and 24-bit local ID. Case-insensitive
/// plugin names are normalized; no runtime slot is ever persisted.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FormKey(String);
impl FormKey {
    pub fn new(plugin: &str, local: u32) -> Option<Self> {
        let key = Self(format!("{}:{local:06x}", plugin.to_ascii_lowercase()));
        key.parts()?;
        (local <= 0xffffff).then_some(key)
    }
    pub fn parts(&self) -> Option<(&str, u32)> {
        let (plugin, id) = self.0.rsplit_once(':')?;
        if plugin.is_empty()
            || plugin.len() > 255
            || plugin != plugin.to_ascii_lowercase()
            || plugin.contains(['/', '\\', ':', '\0'])
            || id.len() != 6
            || !id.bytes().all(|b| b.is_ascii_hexdigit())
            || id != id.to_ascii_lowercase()
        {
            return None;
        }
        let local = u32::from_str_radix(id, 16).ok()?;
        (local != 0).then_some((plugin, local))
    }
}
pub const MAX_STACKS: usize = 256;
pub const MAX_COUNT: u32 = 1_000_000;
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MerchantStock {
    pub caps: u32,
    // Strategic water cargo is already saved in Party.cargo. Only the excess
    // belongs to the personal merchant inventory.
    pub water_extra: u32,
    pub goods: BTreeMap<u32, u32>,
    /// Foreign-origin items; old base-master manifests remain readable.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub foreign_goods: BTreeMap<FormKey, u32>,
    // None = older/non-military stock. Some(empty) = issued, but no verified gear.
    // Zero counts retain the item identity after loss; no re-issue on stream-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve: Option<BTreeMap<u32, u32>>,
}
impl MerchantStock {
    pub fn valid(&self) -> bool {
        self.caps <= MAX_COUNT
            && self.water_extra <= MAX_COUNT
            && self.goods.len() + self.foreign_goods.len() <= MAX_STACKS
            && self.foreign_goods.iter().all(|(k, &q)| {
                k.parts().is_some_and(|(p, _)| p != "falloutnv.esm") && (1..=MAX_COUNT).contains(&q)
            })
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
