//! Habillage « Human » d'Ubuntu 8.04 (2008) : beige, brun et orange, boutons bombés,
//! repris du Gestionnaire de mises à jour.

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, ColorImage, Context, CornerRadius, FontData, FontDefinitions,
    FontFamily, FontId, Id, Painter, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextureHandle,
    TextureId, TextureOptions, Ui,
};
use std::sync::Arc;

pub const FOND: Color32 = Color32::from_rgb(0xEF, 0xEB, 0xE7);
pub const FOND2: Color32 = Color32::from_rgb(0xE2, 0xDC, 0xD4);
pub const BORD: Color32 = Color32::from_rgb(0xA6, 0x9C, 0x91);
pub const TEXTE: Color32 = Color32::from_rgb(0x1A, 0x1A, 0x1A);
pub const GRIS: Color32 = Color32::from_rgb(0x55, 0x57, 0x53);
pub const SEL: Color32 = Color32::from_rgb(0xE5, 0x82, 0x2E);
pub const BLANC: Color32 = Color32::WHITE;
pub const LIGNE_PAIRE: Color32 = Color32::from_rgb(0xF7, 0xF5, 0xF2);
pub const VERT: Color32 = Color32::from_rgb(0x4E, 0x9A, 0x06);
pub const ROUGE: Color32 = Color32::from_rgb(0xCC, 0x00, 0x00);
pub const BRUN_FONCE: Color32 = Color32::from_rgb(0x5A, 0x43, 0x30);

pub fn gras() -> FontFamily {
    FontFamily::Name("gras".into())
}

pub fn police(t: f32) -> FontId {
    FontId::new(t, FontFamily::Proportional)
}

pub fn police_gras(t: f32) -> FontId {
    FontId::new(t, gras())
}

/// Polices DejaVu Sans (celles d'Ubuntu 8.04) et visuels Human.
pub fn installer(ctx: &Context) {
    let mut polices = FontDefinitions::default();
    let normal = ["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"];
    let gras_f = ["/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"];
    let mono = ["/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"];
    let mut charger = |nom: &str, chemins: &[&str]| -> bool {
        for c in chemins {
            if let Ok(o) = std::fs::read(c) {
                polices.font_data.insert(nom.into(), Arc::new(FontData::from_owned(o)));
                return true;
            }
        }
        false
    };
    let a_normal = charger("dejavu", &normal);
    let a_gras = charger("dejavu-gras", &gras_f);
    let a_mono = charger("dejavu-mono", &mono);
    if a_normal {
        polices.families.entry(FontFamily::Proportional).or_default().insert(0, "dejavu".into());
    }
    if a_mono {
        polices.families.entry(FontFamily::Monospace).or_default().insert(0, "dejavu-mono".into());
    }
    let mut famille_gras = Vec::new();
    if a_gras {
        famille_gras.push("dejavu-gras".to_string());
    }
    famille_gras.extend(polices.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    polices.families.insert(gras(), famille_gras);
    ctx.set_fonts(polices);

    let mut v = egui::Visuals::light();
    v.panel_fill = FOND;
    v.window_fill = FOND;
    v.extreme_bg_color = BLANC;
    v.faint_bg_color = LIGNE_PAIRE;
    v.override_text_color = Some(TEXTE);
    v.selection.bg_fill = SEL;
    v.selection.stroke = Stroke::new(1.0, BLANC);
    v.hyperlink_color = Color32::from_rgb(0x20, 0x4A, 0x87);
    v.window_stroke = Stroke::new(1.0, Color32::from_rgb(0x5E, 0x46, 0x30));
    v.window_corner_radius = CornerRadius::same(6);
    v.menu_corner_radius = CornerRadius::same(3);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = FOND;
    w.noninteractive.weak_bg_fill = FOND;
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORD);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXTE);
    w.inactive.bg_fill = Color32::from_rgb(0xF4, 0xF1, 0xEC);
    w.inactive.weak_bg_fill = Color32::from_rgb(0xF4, 0xF1, 0xEC);
    w.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x9C, 0x92, 0x86));
    w.inactive.fg_stroke = Stroke::new(1.0, TEXTE);
    w.inactive.corner_radius = CornerRadius::same(3);
    w.hovered.bg_fill = Color32::from_rgb(0xFB, 0xF9, 0xF6);
    w.hovered.weak_bg_fill = Color32::from_rgb(0xFB, 0xF9, 0xF6);
    w.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0xB8, 0x8A, 0x5C));
    w.hovered.fg_stroke = Stroke::new(1.0, TEXTE);
    w.hovered.corner_radius = CornerRadius::same(3);
    w.hovered.expansion = 0.0;
    w.active.bg_fill = Color32::from_rgb(0xD9, 0xD1, 0xC7);
    w.active.weak_bg_fill = Color32::from_rgb(0xD9, 0xD1, 0xC7);
    w.active.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x8B, 0x6A, 0x48));
    w.active.fg_stroke = Stroke::new(1.0, TEXTE);
    w.active.corner_radius = CornerRadius::same(3);
    w.active.expansion = 0.0;
    w.open = w.active;
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(6.0, 5.0);
        s.spacing.button_padding = vec2(9.0, 4.0);
        s.spacing.interact_size.y = 24.0;
        s.text_styles.insert(egui::TextStyle::Body, police(13.0));
        s.text_styles.insert(egui::TextStyle::Button, police(13.0));
        s.text_styles.insert(egui::TextStyle::Small, police(11.0));
        s.text_styles.insert(egui::TextStyle::Heading, police_gras(16.0));
        s.text_styles.insert(egui::TextStyle::Monospace, FontId::monospace(12.0));
    });
}

// ---------------------------------------------------------------------------
//  Dégradés : une petite texture verticale, étirée sur le rectangle
// ---------------------------------------------------------------------------
fn texture_degrade(ctx: &Context, haut: Color32, bas: Color32) -> TextureId {
    let id = Id::unique(("degrade", haut.to_array(), bas.to_array()));
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t.id();
    }
    let n = 32;
    let pixels: Vec<Color32> = (0..n)
        .map(|i| {
            let t = i as f32 / (n - 1) as f32;
            melange(haut, bas, t)
        })
        .collect();
    let img = ColorImage::new([1, n], pixels);
    let h = ctx.load_texture(format!("degrade-{id:?}"), img, TextureOptions::LINEAR);
    let tid = h.id();
    ctx.data_mut(|d| d.insert_temp(id, h));
    tid
}

pub fn melange(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}

pub fn degrade(p: &Painter, rect: Rect, haut: Color32, bas: Color32, rayon: u8) {
    let tex = texture_degrade(p.ctx(), haut, bas);
    let uv = Rect::from_min_max(pos2(0.5, 0.5 / 32.0), pos2(0.5, 1.0 - 0.5 / 32.0));
    p.add(Shape::Rect(
        egui::epaint::RectShape::filled(rect, CornerRadius::same(rayon), BLANC).with_texture(tex, uv),
    ));
}

// ---------------------------------------------------------------------------
//  Bouton bombé GNOME 2

// ---------------------------------------------------------------------------
//  Bouton bombé GNOME 2
// ---------------------------------------------------------------------------
pub fn bouton(ui: &mut Ui, texte: &str, principal: bool) -> Response {
    let f = if principal { police_gras(13.0) } else { police(13.0) };
    let galet = ui.painter().layout_no_wrap(texte.to_string(), f.clone(), TEXTE);
    let taille = vec2((galet.size().x + 26.0).max(96.0), 30.0);
    let (rect, rep) = ui.allocate_exact_size(taille, Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let (haut, bas, bord) = if rep.is_pointer_button_down_on() {
            (Color32::from_rgb(0xCF, 0xC6, 0xBA), Color32::from_rgb(0xE4, 0xDE, 0xD6), Color32::from_rgb(0x8B, 0x6A, 0x48))
        } else if rep.hovered() {
            (Color32::from_rgb(0xFF, 0xFF, 0xFF), Color32::from_rgb(0xEE, 0xE8, 0xE0), Color32::from_rgb(0xB8, 0x8A, 0x5C))
        } else {
            (Color32::from_rgb(0xFD, 0xFC, 0xFA), Color32::from_rgb(0xDF, 0xD8, 0xCF), Color32::from_rgb(0x9C, 0x92, 0x86))
        };
        degrade(p, rect.shrink(0.5), haut, bas, 4);
        p.rect_stroke(rect.shrink(0.5), 4, Stroke::new(1.0, bord), StrokeKind::Inside);
        if principal {
            p.rect_stroke(rect.shrink(2.0), 3, Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xE5, 0x82, 0x2E, 150)), StrokeKind::Inside);
        }
        p.text(rect.center(), Align2::CENTER_CENTER, texte, f, TEXTE);
    }
    rep.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Essais : GI_CAPTURE=fichier.ppm enregistre la fenêtre après GI_CAPTURE_T secondes puis quitte.
pub fn capture_essai(ctx: &Context) {
    let Some(chemin) = std::env::var_os("GI_CAPTURE") else { return };
    let t: f64 = std::env::var("GI_CAPTURE_T").ok().and_then(|v| v.parse().ok()).unwrap_or(6.0);
    let id = Id::unique("capture_faite");
    if ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        return;
    }
    ctx.request_repaint();
    if ctx.input(|i| i.time) < t {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, true));
    ctx.request_screenshot(move |img| {
        let [w, h] = img.size;
        let mut o = format!("P6\n{w} {h}\n255\n").into_bytes();
        for p in &img.pixels {
            o.extend_from_slice(&[p.r(), p.g(), p.b()]);
        }
        let _ = std::fs::write(&chemin, o);
        std::process::exit(0);
    });
}
