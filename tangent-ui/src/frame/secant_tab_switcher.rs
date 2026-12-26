//! The Ctrl+Tab tab switcher's look: a centred overlay carousel with one card
//! per open tab of the space (a page preview, its favicon and title), the
//! selected card centred and front-most and its neighbours fanned out
//! smaller and dimmer to both sides. A pill under the carousel carries the
//! selected tab's favicon and title, the ring's position dots and an
//! `N / M` counter.
//!
//! Paint and hit-testing keys only: the frame's [`super::tab_switcher`]
//! state machine decides what is open and selected, and the overlay routes a
//! press on a card by its key (`card_key`).

use secant::prelude::*;
use secant_kit::chrome::{Glyph, glyph};

use super::secant_favicons;
use super::secant_host::paint;
use crate::state::Png;
use crate::theme::Theme;
use crate::ui_types::{Hsla, hsla};

/// Full-window stage key: the overlay publishes it as an input claim while
/// the switcher is open.
pub(crate) const STAGE: &str = "tab-switcher";
/// The pill under the carousel.
pub(crate) const PILL: &str = "tab-switcher-pill";

/// One card's key; the overlay maps a press inside it back to its ring index.
pub(crate) fn card_key(index: usize) -> String {
    format!("tab-switcher-card-{index}")
}

/// How many neighbours on either side of the selected card are drawn.
const FAN: i32 = 3;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CardModel {
    pub title: String,
    /// The page's site, shown in the preview's address bar.
    pub host: String,
    pub favicon_png: Option<Png>,
    /// The preview's page tint, top and bottom.
    pub tint_top: Hsla,
    pub tint_bottom: Hsla,
    /// The tab the window shows now.
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TabSwitcherModel {
    pub cards: Vec<CardModel>,
    pub selected: usize,
    /// Presence visibility `0..=1`.
    pub visibility: f32,
    /// Open for input; false while it leaves.
    pub opening: bool,
    pub dark: bool,
    pub scrim: Hsla,
    pub card_bg: Hsla,
    pub card_border: Hsla,
    pub pill_bg: Hsla,
    pub pill_border: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub accent: Hsla,
}

impl TabSwitcherModel {
    pub(crate) fn capture(projection: &super::tab_switcher::TabSwitcherProjection, theme: &Theme) -> Self {
        let dark = theme.appearance.is_dark();
        let light = if dark { 0.36 } else { 0.78 };
        let cards = projection
            .cards
            .iter()
            .map(|card| {
                let host = display_host(&card.url);
                let (hue, sat) = match card.accent {
                    Some(color) => (color.h, (color.s * 0.55).clamp(0.08, 0.42)),
                    None => (hue_of(&host), 0.20),
                };
                CardModel {
                    title: card.title.clone(),
                    host,
                    favicon_png: card.favicon_png.clone(),
                    tint_top: hsla(hue, sat, light, 1.0),
                    tint_bottom: hsla(hue, sat, light - 0.10, 1.0),
                    active: card.active,
                }
            })
            .collect();
        let selected = projection.selected.min(projection.cards.len().saturating_sub(1));
        Self {
            cards,
            selected,
            visibility: projection.visibility,
            opening: projection.opening,
            dark,
            scrim: theme.overlay,
            card_bg: theme.palette_bg,
            card_border: theme.border,
            pill_bg: theme.palette_bg.alpha(if dark { 0.84 } else { 0.90 }),
            pill_border: theme.border_strong,
            text_primary: theme.text_primary,
            text_secondary: theme.text_secondary,
            accent: theme.accent,
        }
    }

    /// The counter the pill shows, `N / M` (1-based).
    pub(crate) fn counter(&self) -> String {
        format!("{} / {}", self.selected + 1, self.cards.len())
    }
}

/// The site a page address names, without `www.`.
fn display_host(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_string))
        .map(|host| host.strip_prefix("www.").unwrap_or(&host).to_string())
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| url.to_string())
}

/// A stable hue for a page with no colour of its own.
fn hue_of(name: &str) -> f32 {
    let mut hash: u32 = 2166136261;
    for byte in name.bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(16777619);
    }
    (hash % 360) as f32 / 360.0
}

/// Where one card lands in the carousel: window points, a scale about its
/// centre and an opacity, with `depth` 0 for the selected card and growing
/// for its neighbours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CardPlacement {
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub opacity: f32,
    pub depth: f32,
    pub selected: bool,
}

/// Lay the ring out around `selected` for a window `width` by `height` at
/// presence visibility `visibility`. The ring wraps: stepping past the last
/// card shows the first one arriving from the right, never the whole row
/// flying across.
pub(crate) fn placements(cards: usize, selected: usize, width: f32, height: f32, visibility: f32) -> Vec<CardPlacement> {
    if cards == 0 {
        return Vec::new();
    }
    let visibility = visibility.clamp(0.0, 1.0);
    let card_w = (width * 0.30).clamp(280.0, 420.0);
    let card_h = (card_w * 0.64).round();
    let spacing = card_w * 0.72;
    let center_x = width / 2.0;
    let center_y = height * 0.43;
    let rise = (1.0 - visibility) * super::anim::PANEL_RISE * 2.0;
    let count = cards as i32;
    let mut list = Vec::new();
    for index in 0..cards {
        let mut offset = index as i32 - selected as i32;
        if offset > count / 2 {
            offset -= count;
        } else if offset < -(count / 2) {
            offset += count;
        }
        if offset.abs() > FAN {
            continue;
        }
        let away = offset.abs() as f32;
        let depth = away / FAN as f32;
        let scale = if offset == 0 {
            1.0
        } else {
            1.0 / (1.0 + 0.22 * away)
        } * (0.94 + 0.06 * visibility);
        let opacity = (1.0 / (1.0 + 0.62 * away)) * visibility;
        let x = center_x + offset as f32 * spacing - card_w / 2.0;
        let y = center_y - card_h / 2.0 + away * 16.0 + rise;
        list.push(CardPlacement {
            index,
            x,
            y,
            width: card_w,
            height: card_h,
            scale,
            opacity,
            depth,
            selected: offset == 0,
        });
    }
    list.sort_by(|a, b| b.depth.total_cmp(&a.depth).then(a.index.cmp(&b.index)));
    list
}

/// The switcher's stage: scrim, the carousel's cards and the pill.
pub(crate) fn element(_cx: &mut Cx, model: &TabSwitcherModel, width: f32, height: f32) -> El {
    let vis = model.visibility.clamp(0.0, 1.0);
    let mut root = stack()
        .key(STAGE)
        .fill_width()
        .fill_height()
        .role(Role::Group)
        .label("Tab switcher");
    let scrim = model.scrim.alpha(model.scrim.a * vis);
    root = root.child(el().key("tab-switcher-scrim").inset(0.0).fill(paint(scrim)));
    if model.cards.is_empty() {
        return root;
    }
    let places = placements(model.cards.len(), model.selected, width, height, vis);
    let mut cards = stack().fill_width().fill_height();
    for place in &places {
        if let Some(card) = model.cards.get(place.index) {
            cards = cards.child(card_element(card, place, model, &card_key(place.index)));
        }
    }
    root = root.child(cards);
    root = root.child(pill(model, vis, height));
    root
}

fn card_element(card: &CardModel, place: &CardPlacement, model: &TabSwitcherModel, key: &str) -> El {
    let w = place.width;
    let h = place.height;
    let preview_h = (h * 0.66).round();
    let markup = row()
        .gap(4.0)
        .align(Align::Center)
        .children((0..3).map(|_| el().size(5.0, 5.0).radius(2.5).fill(Paint::white(0.5))));
    let address = row()
        .grow()
        .height(14.0)
        .radius(7.0)
        .fill(Paint::black(0.20))
        .padding_xy(6.0, 0.0)
        .align(Align::Center)
        .child(text(card.host.clone()).font_size(8.5).weight(500.0).ink(Paint::white(0.78)).truncate().decorative());
    let bar = row()
        .fill_width()
        .height(26.0)
        .padding_sides([10.0, 0.0, 10.0, 0.0])
        .gap(6.0)
        .align(Align::Center)
        .child(markup)
        .child(address);
    let face = match card.favicon_png.as_ref().and_then(secant_favicons::bitmap) {
        Some(bitmap) => image(&bitmap).size(34.0, 34.0).radius(9.0).squircle().decorative(),
        None => icon(&glyph(Glyph::Globe)).size(32.0, 32.0).ink(Paint::white(0.82)).decorative(),
    };
    let well = row()
        .size(58.0, 58.0)
        .radius(16.0)
        .squircle()
        .align(Align::Center)
        .justify(Justify::Center)
        .fill(Paint::white(0.14))
        .hairline(Paint::white(0.22))
        .child(face);
    let preview = column()
        .fill_width()
        .height(preview_h)
        .fill(Gradient::vertical().stop(0.0, paint(card.tint_top)).stop(1.0, paint(card.tint_bottom)))
        .child(bar)
        .child(row().fill_width().grow().align(Align::Center).justify(Justify::Center).child(well));
    let caption_face = match card.favicon_png.as_ref().and_then(secant_favicons::bitmap) {
        Some(bitmap) => image(&bitmap).size(16.0, 16.0).radius(4.0).decorative(),
        None => icon(&glyph(Glyph::Globe)).size(15.0, 15.0).ink(paint(model.text_secondary)).decorative(),
    };
    let caption = row()
        .fill_width()
        .grow()
        .padding_sides([12.0, 6.0, 12.0, 6.0])
        .gap(8.0)
        .align(Align::Center)
        .child(caption_face)
        .child(text(card.title.clone()).font_size(13.0).weight(550.0).ink(paint(model.text_primary)).truncate().grow());
    let rim = if place.selected {
        (2.0, paint(model.accent))
    } else {
        (1.0, paint(model.card_border))
    };
    column()
        .key(key)
        .left(place.x)
        .top(place.y)
        .size(w, h)
        .radius(16.0)
        .squircle()
        .clip()
        .fill(paint(model.card_bg))
        .border(rim.0, rim.1)
        .shadow(Shadow::drop(4.0, 18.0).paint(Paint::black(if model.dark { 0.42 } else { 0.22 })))
        .scale(place.scale)
        .opacity(place.opacity)
        .animate(secant::motion::SMOOTH)
        .child(preview)
        .child(caption)
        .role(Role::Button)
        .label(card.title.clone())
}

fn pill(model: &TabSwitcherModel, vis: f32, height: f32) -> El {
    let Some(card) = model.cards.get(model.selected) else {
        return row().decorative();
    };
    let face = match card.favicon_png.as_ref().and_then(secant_favicons::bitmap) {
        Some(bitmap) => image(&bitmap).size(16.0, 16.0).radius(4.0).decorative(),
        None => icon(&glyph(Glyph::Globe)).size(15.0, 15.0).ink(paint(model.text_secondary)).decorative(),
    };
    let count = model.cards.len();
    let window = if count <= 9 {
        0..count
    } else {
        let start = model.selected.saturating_sub(4).min(count - 9);
        start..start + 9
    };
    let dots = row().gap(4.0).align(Align::Center).children(window.map(|index| {
        let on = index == model.selected;
        el()
            .width(if on { 16.0 } else { 6.0 })
            .height(6.0)
            .radius(3.0)
            .fill(paint(if on { model.accent } else { model.text_secondary.alpha(0.38) }))
    }));
    let content = row()
        .key(PILL)
        .height(44.0)
        .padding_xy(16.0, 0.0)
        .gap(10.0)
        .align(Align::Center)
        .radius(22.0)
        .squircle()
        .fill(paint(model.pill_bg))
        .border(1.0, paint(model.pill_border))
        .shadow(Shadow::drop(2.0, 12.0).paint(Paint::black(if model.dark { 0.35 } else { 0.16 })))
        .child(face)
        .child(text(card.title.clone()).font_size(13.0).weight(550.0).ink(paint(model.text_primary)).max_width(220.0).truncate())
        .child(dots)
        .child(text(model.counter()).font_size(12.0).weight(500.0).ink(paint(model.text_secondary)));
    row()
        .left(0.0)
        .right(0.0)
        .top(height - 78.0)
        .justify(Justify::Center)
        .opacity(vis)
        .translate(0.0, (1.0 - vis) * super::anim::PANEL_RISE)
        .child(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::SpaceTheme;

    fn projection(cards: usize, selected: usize) -> super::super::tab_switcher::TabSwitcherProjection {
        super::super::tab_switcher::TabSwitcherProjection {
            cards: (0..cards)
                .map(|i| crate::state::TabSwitcherCard {
                    title: format!("Tab {}", i + 1),
                    url: format!("https://www.site-{}.example/page", i + 1),
                    favicon_png: None,
                    accent: None,
                    active: i == 0,
                })
                .collect(),
            selected,
            visibility: 1.0,
            opening: true,
        }
    }

    #[test]
    fn the_selected_card_sits_centred_and_front_most_and_neighbours_fan_out() {
        let width = 1400.0;
        let height = 900.0;
        let places = placements(5, 2, width, height, 1.0);
        assert_eq!(places.len(), 5);
        let centre = places.last().expect("selected is drawn last");
        assert!(centre.selected && centre.index == 2);
        assert_eq!(centre.scale, 1.0);
        assert_eq!(centre.opacity, 1.0);
        assert!((centre.x + centre.width / 2.0 - width / 2.0).abs() < 1e-3);
        let left = places.iter().find(|p| p.index == 1).unwrap();
        let right = places.iter().find(|p| p.index == 3).unwrap();
        assert!(left.x < centre.x && right.x > centre.x);
        assert!(left.scale < centre.scale && right.scale < centre.scale);
        assert!(left.opacity < centre.opacity && right.opacity < centre.opacity);
        assert!(left.scale == right.scale);
        // Farther cards are smaller and dimmer still, and stand lower.
        let far_left = places.iter().find(|p| p.index == 0).unwrap();
        let far_right = places.iter().find(|p| p.index == 4).unwrap();
        assert!(far_left.scale < left.scale && far_right.scale < right.scale);
        assert!(far_left.opacity < left.opacity && far_right.opacity < right.opacity);
        assert!(left.y > centre.y && far_left.y > left.y);
    }

    #[test]
    fn the_fan_wraps_with_the_ring_instead_of_flying_across() {
        let places = placements(5, 0, 1200.0, 800.0, 1.0);
        // The card before the first is the last, drawn to the LEFT of it.
        let wrap = places.iter().find(|p| p.index == 4).unwrap();
        let centre = places.iter().find(|p| p.index == 0).unwrap();
        assert!(centre.selected);
        assert!(wrap.x < centre.x, "the last card arrives from the left");
        assert!(wrap.depth > 0.0);
    }

    #[test]
    fn opening_starts_smaller_dimmer_and_lifted_then_settles() {
        let at_rest = placements(3, 0, 1200.0, 800.0, 1.0);
        let entered = placements(3, 0, 1200.0, 800.0, 0.5);
        let centre_rest = at_rest.iter().find(|p| p.selected).unwrap();
        let centre_entered = entered.iter().find(|p| p.selected).unwrap();
        assert!(centre_entered.opacity < centre_rest.opacity);
        assert!(centre_entered.scale < centre_rest.scale);
        assert!(centre_entered.y > centre_rest.y, "rises into place");
        let gone = placements(3, 0, 1200.0, 800.0, 0.0);
        assert!(gone.iter().all(|p| p.opacity == 0.0));
    }

    #[test]
    fn the_pill_shows_the_selected_tab_and_its_place_in_the_ring() {
        let model = TabSwitcherModel::capture(&projection(5, 2), &Theme::default_dark());
        assert_eq!(model.counter(), "3 / 5");
        assert_eq!(model.cards[0].host, "site-1.example");
        assert_eq!(model.cards[2].title, "Tab 3");
        assert!(model.cards[0].active && !model.cards[1].active);
        assert!(model.opening);
    }

    #[test]
    fn a_page_tint_shapes_its_card_in_both_appearances() {
        let mut with_tint = projection(1, 0);
        with_tint.cards[0].accent = Some(hsla(0.6, 0.8, 0.5, 1.0));
        for appearance in [crate::theme::Appearance::Dark, crate::theme::Appearance::Light] {
            let theme = Theme::resolve(&SpaceTheme { appearance, ..SpaceTheme::default_dark() });
            let model = TabSwitcherModel::capture(&with_tint, &theme);
            let card = &model.cards[0];
            assert!((card.tint_top.h - 0.6).abs() < 1e-4, "keeps the page's own hue");
            assert!(card.tint_top.l > card.tint_bottom.l);
        }
    }
}

#[cfg(test)]
mod png_tests {
    use super::*;
    use crate::frame::secant_about::tests::{over_wallpaper, snapshot};
    use crate::theme::SpaceTheme;

    /// The carousel and its pill over a desktop, per appearance, to PNG:
    /// `TANGENT_SECANT_PNG_DIR` names the directory.
    #[test]
    #[ignore = "writes PNGs; run on demand"]
    fn tab_switcher_pngs() {
        let mut gpu = secant::gpu::Headless::new().expect("a GPU");
        for (name, appearance) in [("dark", crate::theme::Appearance::Dark), ("light", crate::theme::Appearance::Light)] {
            let theme = Theme::resolve(&SpaceTheme { appearance, ..SpaceTheme::default_dark() });
            let mut projection = super::super::tab_switcher::TabSwitcherProjection {
                cards: (0..5)
                    .map(|index| crate::state::TabSwitcherCard {
                        title: ["Tangent", "Hacker News", "GitHub · tangent", "Mail", "Design notes"][index].into(),
                        url: ["https://tangent.place/", "https://news.ycombinator.com/", "https://github.com/d4mr/tangent", "https://mail.example.com/", "https://notes.example.com/"][index].into(),
                        favicon_png: None,
                        accent: None,
                        active: index == 0,
                    })
                    .collect(),
                selected: 1,
                visibility: 1.0,
                opening: true,
            };
            projection.selected = 1;
            let model = TabSwitcherModel::capture(&projection, &theme);
            let body = model.clone();
            let dark = appearance.is_dark();
            let mut ui = Ui::new(
                ThemeSpec { seed: Seed::new(0.26, 0.7, 265.0), appearance: Appearance::Dark },
                move |cx| over_wallpaper(dark, element(cx, &body, 1280.0, 800.0)),
            );
            ui.set_reduced_motion(true);
            ui.settle(1280.0, 800.0, 1.0 / 60.0, 60);
            snapshot(&mut gpu, &ui, (1280.0, 800.0), &format!("tab-switcher-{name}"));
        }
    }
}
