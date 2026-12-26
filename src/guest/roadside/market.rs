//! The Road Exchange: one retained, modal two-sided trade ledger.
//! Native rows provide real inventory counts, not a synthetic vendor list.
//! No cross-grid drag: the pinned host only drops inside the originating grid.
use super::*;
use crate::trade::{self, Failure, Inventory, Offer, Side, CAPS};
use nvforever_codemod::{
    v02::hud_overlay::{Rgba, TextAlign},
    v03::{
        ui_menus, UiButtonSpec, UiLabelSpec, UiLayoutMode, UiListItem, UiMenuEvent,
        UiMenuEventKind, UiMenuOwnedHandle, UiPanelSpec, UiScrollListSpec, UiWidgetKind,
        UiWidgetSpec,
    },
};
use std::collections::BTreeSet;

const PANEL: &str = "alife-road-exchange";
const MAX_ROWS: usize = 96;
const SCAN_LIMIT: usize = 512;
const CREAM: Rgba = Rgba {
    r: 0.86,
    g: 0.84,
    b: 0.71,
    a: 1.,
};
const BRASS: Rgba = Rgba {
    r: 0.77,
    g: 0.61,
    b: 0.32,
    a: 1.,
};
const GREEN: Rgba = Rgba {
    r: 0.57,
    g: 0.76,
    b: 0.55,
    a: 1.,
};

#[derive(Clone)]
struct Row {
    id: u32,
    name: String,
    count: i32,
    price: i32,
}

fn side_index(side: Side) -> usize {
    usize::from(side == Side::Merchant)
}

struct ActualInventory {
    player: u32,
    merchant: u32,
}

impl ActualInventory {
    fn holder(&self, side: Side) -> u32 {
        if side == Side::Player {
            self.player
        } else {
            self.merchant
        }
    }
}
impl Inventory for ActualInventory {
    fn count(&self, side: Side, item: u32) -> i32 {
        inventory::count(self.holder(side), item)
    }
    fn change(&mut self, side: Side, item: u32, delta: i32) -> bool {
        let holder = self.holder(side);
        if delta > 0 {
            inventory::add(holder, item, delta, true).is_ok()
        } else if delta < 0 {
            delta
                .checked_abs()
                .is_some_and(|amount| inventory::remove(holder, item, amount, true).is_ok())
        } else {
            true
        }
    }
}

// The SDK supplies only counts, not condition/instance identity. Limit this
// first version to stackable goods, excluding quest/non-playable/equipped
// items and missing or nonpositive values. Do not trade weapons or armor.
fn quote(item: u32, side: Side, equipped: &BTreeSet<u32>, known: [u32; 2]) -> Option<i32> {
    if item == 0
        || item == CAPS
        || equipped.contains(&item)
        || (!cfg!(feature = "debug-proxies") && warehouse::identity(item).is_none())
    {
        return None;
    }
    if !matches!(
        forms::form_type(item).ok()?.as_str(),
        "AMMO" | "ALCH" | "MISC"
    ) {
        return None;
    }
    if forms::keywords_or_flags(item)
        .iter()
        .any(|f| matches!(f.as_str(), "Quest Item" | "Non-Playable"))
    {
        return None;
    }
    let ask = if item == known[0] {
        10
    } else if item == known[1] {
        35
    } else {
        let base = forms::value(item).filter(|v| *v > 0)?;
        trade::price(base, Side::Merchant)
    };
    Some(if side == Side::Merchant {
        ask
    } else {
        (ask * 3 / 5).max(1)
    })
}

fn name(id: u32) -> String {
    let cleaned: String = forms::name(id)
        .or_else(|| forms::editor_id(id))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("Item {id:08X}"))
        .chars()
        .filter(|c| !c.is_control())
        .take(28)
        .collect();
    if cleaned.trim().is_empty() {
        format!("Item {id:08X}")
    } else {
        cleaned
    }
}

fn equipped(holder: u32) -> BTreeSet<u32> {
    actors::equipped(holder).into_iter().collect()
}

fn read_rows(inv: &ActualInventory, side: Side, known: [u32; 2]) -> Vec<Row> {
    let holder = inv.holder(side);
    let equipment = equipped(holder);
    let mut seen = BTreeSet::new();
    let mut rows: Vec<_> = inventory::items(holder)
        .into_iter()
        .take(SCAN_LIMIT)
        .filter_map(|s| {
            if s.count <= 0 || !seen.insert(s.item) {
                return None;
            }
            let price = quote(s.item, side, &equipment, known)?;
            Some(Row {
                id: s.item,
                name: name(s.item),
                count: s.count,
                price,
            })
        })
        .take(MAX_ROWS)
        .collect();
    rows.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.id.cmp(&b.id))
    });
    rows
}

pub(super) struct Market {
    panel: UiMenuOwnedHandle,
    party_id: usize,
    inv: ActualInventory,
    known: [u32; 2],
    stocks: [Vec<Row>; 2],
    caps: [i32; 2],
    selected: [Option<u32>; 4],
    offer: Offer,
    notice: String,
    pub faulted: bool,
}

impl Market {
    pub fn open(merchant: u32, known: [u32; 2], party: Party, id: usize) -> Result<Self> {
        let inv = ActualInventory {
            player: refs::player(),
            merchant,
        };
        let (_, to) = party.endpoints();
        let title = format!(
            "Road Exchange | {} - bound for {}",
            Formation::of(id).label(),
            TOWNS[to].0
        );
        let panel = ui_menus::create_panel(&UiPanelSpec {
            panel_key: PANEL.into(),
            title,
            x: 0.055,
            y: 0.025,
            w: 0.89,
            h: 0.95,
            modal: true,
            layout: UiLayoutMode::Grid,
            grid_columns: 4,
            bg_color: Rgba {
                r: 0.087,
                g: 0.103,
                b: 0.079,
                a: 0.98,
            },
            border_color: BRASS,
            accent_color: Rgba {
                r: 0.39,
                g: 0.48,
                b: 0.26,
                a: 1.,
            },
            visible: true,
        })
        .map_err(message)?;
        let mut s = Self {
            panel,
            party_id: id,
            inv,
            known,
            stocks: [vec![], vec![]],
            caps: [0; 2],
            selected: [None; 4],
            offer: Offer::default(),
            faulted: false,
            notice: if Formation::of(id) == Formation::NcrSupply {
                "Select goods to exchange. Uniforms, helmets and arms are reserved for NCR issue."
            } else {
                "Select a stack, then add it to your offer or request. Exchange commits both."
            }
            .into(),
        };
        s.refresh();
        if let Err(e) = s.render() {
            s.close();
            return Err(e);
        }
        Ok(s)
    }

    pub fn merchant(&self) -> u32 {
        self.inv.merchant
    }

    pub fn matches(&self, e: &UiMenuEvent) -> bool {
        e.panel.token == self.panel.token && e.panel.kind == self.panel.kind && e.panel_key == PANEL
    }

    pub fn close(self) {
        if let Err(e) = ui_menus::destroy_panel(self.panel) {
            let _ = ui_menus::set_panel_visible(self.panel, false);
            log::write(
                log::Level::Warn,
                &format!("A-Life trade close: {}", e.message),
            );
        }
    }

    fn refresh(&mut self) {
        for side in [Side::Player, Side::Merchant] {
            let i = side_index(side);
            self.stocks[i] = read_rows(&self.inv, side, self.known);
            self.caps[i] = self.inv.count(side, CAPS).max(0);
        }
        self.selected = [None; 4];
    }

    fn widget(&self, id: &str, order: i32, span: u32, kind: UiWidgetKind) -> Result<()> {
        ui_menus::upsert_widget(
            self.panel,
            &UiWidgetSpec {
                widget_id: id.into(),
                kind,
                parent_tab: None,
                order,
                grid_span: span,
            },
        )
        .map_err(message)
    }

    fn label(
        &self,
        id: &str,
        order: i32,
        span: u32,
        text: String,
        color: Rgba,
        size: f32,
    ) -> Result<()> {
        self.widget(
            id,
            order,
            span,
            UiWidgetKind::Label(UiLabelSpec {
                text,
                font_size: size,
                color,
                align: TextAlign::Left,
            }),
        )
    }

    fn button(
        &self,
        id: &str,
        order: i32,
        span: u32,
        text: &str,
        enabled: bool,
        accent: bool,
    ) -> Result<()> {
        self.widget(
            id,
            order,
            span,
            UiWidgetKind::Button(UiButtonSpec {
                label: text.into(),
                enabled,
                accent,
            }),
        )
    }

    fn row(&self, side: Side, id: u32) -> Option<&Row> {
        self.stocks[side_index(side)].iter().find(|r| r.id == id)
    }

    fn stock_list(&self, side: Side) -> UiWidgetKind {
        let i = side_index(side);
        UiWidgetKind::ScrollList(UiScrollListSpec {
            items: self.stocks[i]
                .iter()
                .map(|r| {
                    let reserved = self
                        .offer
                        .line(r.id)
                        .filter(|l| l.side == side)
                        .map_or(0, |l| l.quantity);
                    UiListItem {
                        id: r.id.to_string(),
                        label: r.name.clone(),
                        sublabel: Some(format!("{} caps / unit", r.price)),
                        badge: Some(format!("x{}", r.count - reserved)),
                    }
                })
                .collect(),
            selected_id: self.selected[i].map(|id| id.to_string()),
            max_height_px: 176.,
        })
    }

    fn offer_list(&self, side: Side) -> UiWidgetKind {
        let i = side_index(side);
        UiWidgetKind::ScrollList(UiScrollListSpec {
            items: self
                .offer
                .lines()
                .filter(|l| l.side == side)
                .map(|l| UiListItem {
                    id: l.item.to_string(),
                    label: self
                        .row(side, l.item)
                        .map(|r| r.name.clone())
                        .unwrap_or_else(|| format!("Item {:08X}", l.item)),
                    sublabel: Some(format!(
                        "{} caps",
                        i64::from(l.quantity) * i64::from(l.price)
                    )),
                    badge: Some(format!("x{}", l.quantity)),
                })
                .collect(),
            selected_id: self.selected[i + 2].map(|id| id.to_string()),
            max_height_px: 100.,
        })
    }

    fn render(&self) -> Result<()> {
        let (sold, bought) = self.offer.totals();
        let net = bought - sold;
        let affordable = if net > 0 {
            net <= i64::from(self.caps[0])
        } else {
            -net <= i64::from(self.caps[1])
        };
        self.label(
            "pack-title",
            0,
            2,
            format!("YOUR PACK   |   {} caps", self.caps[0]),
            CREAM,
            19.,
        )?;
        self.label(
            "stock-title",
            1,
            2,
            format!("TRADER STOCK   |   {} caps", self.caps[1]),
            CREAM,
            19.,
        )?;
        self.widget("pack", 2, 2, self.stock_list(Side::Player))?;
        self.widget("stock", 3, 2, self.stock_list(Side::Merchant))?;
        self.button(
            "sell-1",
            4,
            1,
            "Offer +1",
            self.selected[0].is_some(),
            false,
        )?;
        self.button(
            "sell-5",
            5,
            1,
            "Offer +5",
            self.selected[0].is_some(),
            false,
        )?;
        self.button(
            "buy-1",
            6,
            1,
            "Request +1",
            self.selected[1].is_some(),
            false,
        )?;
        self.button(
            "buy-5",
            7,
            1,
            "Request +5",
            self.selected[1].is_some(),
            false,
        )?;
        self.label(
            "offered-title",
            8,
            2,
            format!("YOU OFFER   |   {sold} caps"),
            BRASS,
            16.,
        )?;
        self.label(
            "requested-title",
            9,
            2,
            format!("YOU RECEIVE   |   {bought} caps"),
            BRASS,
            16.,
        )?;
        self.widget("offered", 10, 2, self.offer_list(Side::Player))?;
        self.widget("requested", 11, 2, self.offer_list(Side::Merchant))?;
        self.button(
            "sell-minus",
            12,
            2,
            "Return selected x1",
            self.selected[2].is_some(),
            false,
        )?;
        self.button(
            "buy-minus",
            13,
            2,
            "Return selected x1",
            self.selected[3].is_some(),
            false,
        )?;
        let balance = if net > 0 {
            format!("You pay {net} caps")
        } else if net < 0 {
            format!("Trader pays {} caps", -net)
        } else {
            "Even exchange".into()
        };
        self.label(
            "balance",
            14,
            4,
            if affordable {
                balance
            } else {
                format!("{balance} — insufficient caps")
            },
            if affordable { GREEN } else { BRASS },
            20.,
        )?;
        self.button(
            "clear",
            15,
            2,
            "Clear offer",
            self.offer.lines().next().is_some(),
            false,
        )?;
        self.button(
            "exchange",
            16,
            2,
            "Complete exchange",
            affordable && self.offer.lines().next().is_some(),
            true,
        )?;
        self.label("notice", 17, 4, self.notice.clone(), CREAM, 13.)?;
        Ok(())
    }

    fn add(&mut self, side: Side, n: i32) {
        let i = side_index(side);
        if let Some(id) = self.selected[i] {
            if let Some(row) = self.row(side, id) {
                let (count, price) = (row.count, row.price);
                self.notice = match self.offer.add(side, id, n, count, price) {
                    Ok(()) => "Offer updated. No items have moved yet.".into(),
                    Err(e) => e.into(),
                };
            }
        }
    }

    fn select(&mut self, index: usize, text: &str) {
        let side = if index.is_multiple_of(2) {
            Side::Player
        } else {
            Side::Merchant
        };
        self.selected[index] = text.parse::<u32>().ok().filter(|&id| {
            if index < 2 {
                self.row(side, id).is_some()
            } else {
                self.offer.line(id).is_some_and(|l| l.side == side)
            }
        });
    }

    fn exchange(&mut self) -> bool {
        // Reconfirm category, flags, equipped status and price before writing.
        let equipment = [equipped(self.inv.player), equipped(self.inv.merchant)];
        if self.offer.lines().any(|l| {
            quote(l.item, l.side, &equipment[side_index(l.side)], self.known) != Some(l.price)
        }) {
            self.offer.clear();
            self.refresh();
            self.notice = "Goods or prices changed. Review the refreshed stock.".into();
            return true;
        }
        // A completed trade must fit the persistent manifest. Reject before
        // any transfer rather than silently dropping overflow at stream-out.
        let (sold, bought) = self.offer.totals();
        let max = i64::from(crate::warehouse::MAX_COUNT);
        let caps = i64::from(self.inv.count(Side::Merchant, CAPS)) + bought - sold;
        let new_stacks = self
            .offer
            .lines()
            .filter(|l| l.side == Side::Player && self.inv.count(Side::Merchant, l.item) == 0)
            .count();
        if caps > max
            || inventory::items(self.inv.merchant)
                .len()
                .saturating_add(new_stacks)
                > crate::warehouse::MAX_STACKS
            || self.offer.lines().any(|l| {
                l.side == Side::Player
                    && i64::from(self.inv.count(Side::Merchant, l.item)) + i64::from(l.quantity)
                        > max
            })
        {
            self.notice = "Merchant storage limit; reduce your offer.".into();
            return true;
        }
        match trade::exchange(&mut self.inv, &self.offer) {
            Ok(net) => {
                let (sold, bought) = self.offer.totals();
                self.notice = format!(
                    "Exchange complete. Offered {sold}, received {bought}; net {net:+} caps."
                );
                let lines = self
                    .offer
                    .lines()
                    .map(|l| format!("{:?} {:08X} x{} @{}", l.side, l.item, l.quantity, l.price))
                    .collect::<Vec<_>>()
                    .join(", ");
                log::write(
                    log::Level::Info,
                    &format!(
                        "A-Life exchange party {} | {} | {lines}",
                        self.party_id, self.notice
                    ),
                );
                self.offer.clear();
                self.refresh();
            }
            Err(Failure::Rejected(e) | Failure::RolledBack(e)) => {
                self.notice = e.into();
                self.offer.clear();
                self.refresh();
            }
            Err(Failure::Inconsistent) => {
                let text = "A-Life trade rollback failed. Trade closed; reload your test save.";
                log::write(log::Level::Error, text);
                self.faulted = true;
                let _ = nvforever_codemod::ui::show_message(text);
                return false;
            }
        }
        true
    }

    /// Returns whether the market should stay open. Unknown/stale events
    /// cannot change an offer. Native close/Escape cancels without writes.
    pub fn event(&mut self, e: UiMenuEvent) -> bool {
        if !self.matches(&e) {
            return true;
        }
        match e.kind {
            UiMenuEventKind::PanelClosed => return false,
            UiMenuEventKind::ListSelected => match e.widget_id.as_str() {
                "pack" => self.select(0, &e.text_value),
                "stock" => self.select(1, &e.text_value),
                "offered" => self.select(2, &e.text_value),
                "requested" => self.select(3, &e.text_value),
                _ => return true,
            },
            UiMenuEventKind::Clicked => match e.widget_id.as_str() {
                "sell-1" => self.add(Side::Player, 1),
                "sell-5" => self.add(Side::Player, 5),
                "buy-1" => self.add(Side::Merchant, 1),
                "buy-5" => self.add(Side::Merchant, 5),
                "sell-minus" | "buy-minus" => {
                    let side = if e.widget_id == "sell-minus" {
                        Side::Player
                    } else {
                        Side::Merchant
                    };
                    let i = side_index(side) + 2;
                    if let Some(id) = self.selected[i] {
                        self.offer.remove(side, id);
                        if self.offer.line(id).is_none() {
                            self.selected[i] = None;
                        }
                    }
                }
                "clear" => {
                    self.offer.clear();
                    self.selected[2..].fill(None);
                    self.notice = "Offer cleared.".into();
                }
                "exchange" => {
                    if !self.exchange() {
                        return false;
                    }
                }
                _ => return true,
            },
            _ => return true,
        }
        if let Err(e) = self.render() {
            log::write(log::Level::Warn, &format!("A-Life trade UI: {e}"));
            return false;
        }
        true
    }
}
