use crate::{
    i18n::Language,
    preferences::{Preferences, Theme},
};
use chrono::{Datelike, Local, NaiveDate};
use eframe::egui::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Holiday {
    Winter,
    Halloween,
    March,
    April,
    Victory,
    February,
    Russia,
    Unity,
}
use Holiday::*;

pub fn holiday(date: NaiveDate, lang: Language) -> Option<Holiday> {
    let ru = lang == Language::Russian;
    Some(match (date.month(), date.day()) {
        (12 | 1, _) => Winter,
        (10, 15..) | (11, 1..=3) => Halloween,
        (3, 3..=12) => March,
        (4, 1) => April,
        (5, 1..=12) if ru => Victory,
        (2, 19..=26) if ru => February,
        (6, 12) if ru => Russia,
        (11, 4) if ru => Unity,
        _ => return None,
    })
}
pub fn today(lang: Language) -> Option<Holiday> {
    holiday(Local::now().date_naive(), lang)
}
impl Holiday {
    fn greeting(self, l: Language) -> &'static str {
        (match self {
            Winter => [
                "Поздравляем Вас с Новым годом!",
                "Happy New Year!",
                "¡Feliz Año Nuevo!",
                "Frohes neues Jahr!",
            ],
            Halloween => [
                "Поздравляем Вас с Хэллоуином!",
                "Happy Halloween!",
                "¡Feliz Halloween!",
                "Fröhliches Halloween!",
            ],
            March => [
                "Поздравляем Вас с 8 Марта!",
                "Happy International Women’s Day!",
                "¡Feliz Día de la Mujer!",
                "Alles Gute zum Frauentag!",
            ],
            April => [
                "Поздравляем Вас с Днём смеха!",
                "Happy April Fools’ Day!",
                "¡Feliz 1 de abril!",
                "April, April!",
            ],
            Victory => return "Поздравляем Вас с Днём Победы!",
            February => return "Поздравляем Вас с Днём защитника Отечества!",
            Russia => return "Поздравляем Вас с Днём России!",
            Unity => return "Поздравляем Вас с Днём народного единства!",
        })[l as usize]
    }
}
fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
fn poly(p: &Painter, c: Pos2, s: f32, pts: &[(f32, f32)], color: Color32) {
    p.add(Shape::convex_polygon(
        pts.iter().map(|&(x, y)| c + vec2(x, y) * s).collect(),
        color,
        Stroke::NONE,
    ));
}
const BULBS: [u32; 4] = [0xff5353, 0xffcb43, 0x33ce93, 0x62acff];
pub fn lights(p: &Painter, r: Rect, frame: bool) {
    let corners = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
        r.left_top(),
    ];
    for edge in corners.windows(2).take(if frame { 4 } else { 1 }) {
        let n = (edge[0].distance(edge[1]) / 19.).max(1.) as usize;
        let mut last = edge[0];
        for i in 1..=n {
            let mut q = edge[0].lerp(edge[1], i as f32 / n as f32);
            if !frame {
                q.y += 5. * (i as f32 * 0.42).sin().abs();
            }
            p.line_segment([last, q], Stroke::new(1.3_f32, rgb(0x247455)));
            let color = rgb(BULBS[i % 4]);
            p.circle_filled(q, 6., color.gamma_multiply(0.2));
            p.circle_filled(q, 3., color);
            last = q;
        }
    }
}
fn tree(p: &Painter, c: Pos2) {
    p.rect_filled(Rect::from_center_size(c, vec2(18., 52.)), 3., rgb(0x895337));
    for i in 0..3 {
        let w = 78. - 14. * i as f32;
        let base = c - vec2(0., 14. + 46. * i as f32);
        poly(
            p,
            base,
            1.,
            &[(-w, 0.), (0., -106.), (w, 0.)],
            rgb([0x146353, 0x167965, 0x209779][i]),
        );
        for j in 0..7 {
            let x = j as f32 / 3. - 1.;
            p.circle_filled(
                base + vec2(x * w * 0.65, -14. - x * x * 15.),
                4.5,
                rgb(BULBS[(i + j) % 4]),
            );
        }
    }
    for i in 0..5 {
        let a = emath::Rot2::from_angle(i as f32 * std::f32::consts::TAU / 5.);
        let top = c - vec2(0., 212.);
        p.add(Shape::convex_polygon(
            vec![
                top + a * vec2(-6., 2.),
                top + a * vec2(0., -16.),
                top + a * vec2(6., 2.),
            ],
            rgb(0xffcf45),
            Stroke::NONE,
        ));
    }
}
// Keep the portrait behind seasonal decorations and outside the centered login card.
pub fn login_background(ui: &Ui, prefs: Preferences, holiday: Option<Holiday>) {
    let r = ui.max_rect();
    let space = (r.width() - 430.) * 0.5;
    let scale = ((space - 28.) / 216.)
        .min((r.height() - 140.) / 270.)
        .min(1.65);
    if holiday == Some(Halloween)
        && scale > 0.
        && matches!(prefs.theme, Theme::Dracula | Theme::Alucard)
    {
        let center = r.right_center() - vec2(space * 0.5, 0.);
        portrait(ui.painter(), center, scale, prefs.theme, true);
    }
    if let Some(h) = holiday {
        draw(ui, prefs, h, true);
    }
}

fn portrait(p: &Painter, c: Pos2, s: f32, theme: Theme, show_eyes: bool) {
    let dracula = theme == Theme::Dracula;
    let (moon, cloak, detail) = if dracula {
        (rgb(0x75619d), rgb(0x161426), rgb(0x392946))
    } else {
        (rgb(0xf1dfae), rgb(0x423958), rgb(0x675879))
    };
    let at = |x, y| c + vec2(x, y) * s;
    p.circle_filled(at(0., -37.), 90. * s, moon);
    let shape = |pts: &[(f32, f32)], color| poly(p, c, s, pts, color);
    // Fitted coat, neck and tapered jaw.
    shape(
        &[
            (-88., 112.),
            (-64., 12.),
            (0., -15.),
            (64., 12.),
            (88., 112.),
        ],
        cloak,
    );
    shape(&[(-14., -40.), (14., -40.), (17., 8.), (-17., 8.)], cloak);
    p.circle_filled(at(0., -61.), 27. * s, cloak);
    shape(
        &[
            (-26., -59.),
            (26., -59.),
            (19., -34.),
            (0., -19.),
            (-19., -34.),
        ],
        cloak,
    );
    for side in [-1., 1.] {
        let mirror = |pts: &[(f32, f32)], color| {
            let path: Vec<_> = pts.iter().map(|&(x, y)| (x * side, y)).collect();
            shape(&path, color);
        };
        if dracula {
            mirror(&[(7., 9.), (41., -36.), (84., -59.), (54., 27.)], cloak);
            mirror(&[(15., 3.), (68., -45.), (42., -6.)], detail);
            mirror(&[(0., -73.), (21., -91.), (33., -94.), (24., -59.)], cloak);
            if show_eyes {
                mirror(&[(5., -49.), (18., -54.), (13., -48.)], rgb(0xff526d));
            }
        } else {
            // Long swept locks and a raised collar distinguish Alucard.
            mirror(
                &[(9., -83.), (23., -78.), (38., -46.), (46., 9.), (12., -7.)],
                cloak,
            );
            mirror(&[(21., -74.), (54., -34.), (67., -26.), (42., -34.)], cloak);
            mirror(&[(30., -58.), (57., -9.), (83., 3.), (47., -2.)], cloak);
            mirror(&[(28., -42.), (46., -10.), (62., -4.)], moon);
            mirror(&[(8., 0.), (31., -26.), (27., 9.)], detail);
        }
        mirror(&[(0., 62.), (26., 4.), (45., 15.)], detail);
        mirror(&[(53., 37.), (78., 112.), (59., 112.)], detail);
        p.line_segment([at(0., 22.), at(side * 28., 10.)], (1.4 * s, moon));
    }
    shape(
        &[(0., 16.), (5., 22.), (0., 29.), (-5., 22.)],
        if dracula {
            rgb(0xc63960)
        } else {
            rgb(0xe4bd63)
        },
    );
}

// One random seed per login screen. A new horizontal path starts above the
// viewport on each pass, without allocating or drawing mirrored particles.
fn snowfall(ui: &Ui, r: Rect, color: Color32, reduced_motion: bool) {
    let (time, focused) = if reduced_motion {
        (0.0, false)
    } else {
        ui.input(|i| (i.time, i.focused))
    };
    let seed = ui.data_mut(|data| {
        *data.get_temp_mut_or_insert_with(Id::new("snow-seed"), || {
            getrandom::u64().unwrap_or_else(|_| time.to_bits())
        })
    });
    let count = (r.area() / 8900.).clamp(36., 100.) as u64;
    for index in 0..count {
        let (position, radius) = flake(seed, index, time, r);
        ui.painter().circle_filled(position, radius, color);
    }
    if focused {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
    }
}

fn flake(seed: u64, index: u64, time: f64, r: Rect) -> (Pos2, f32) {
    // SplitMix64 produces independent parameters from a stable particle index.
    let sample = |n: u64| {
        let mut x = seed.wrapping_add(n.wrapping_mul(0x9e3779b97f4a7c15));
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((x ^ (x >> 31)) >> 40) as f32 / 16777216.
    };
    let id = index * 4;
    let depth = sample(id + 1);
    let height = r.height() + 8.;
    let progress = time * f64::from((19. + depth * 32.) / height) + f64::from(sample(id + 2));
    let pass = ((progress.floor() as u64 + 1) << 32) | id;
    let y = progress.fract() as f32 * height;
    let drift = (sample(pass + 1) - 0.5) * 0.24 * y;
    let sway = (sample(id + 3) * std::f32::consts::TAU + y * 0.023).sin() * (4. + depth * 10.);
    let x = (sample(pass) * r.width() + drift + sway).rem_euclid(r.width());
    (r.min + vec2(x, y - 4.), 0.9 + depth * 1.9)
}

pub fn draw(ui: &Ui, prefs: Preferences, h: Holiday, login: bool) {
    let p = ui.painter();
    let r = ui.max_rect();
    let c = pos2(r.center().x, r.top() + 16.);
    let accent = prefs.theme.palette().accent;
    if login {
        p.text(
            c,
            Align2::CENTER_CENTER,
            h.greeting(prefs.language),
            FontId::proportional(16.),
            accent,
        );
    }
    for side in [-1., 1.] {
        let a = c + vec2(side * if login { 250. } else { 218. }, 0.);
        match h {
            Winter if login => {
                let snow = if prefs.theme.is_light() {
                    rgb(0xc9dff6)
                } else {
                    rgb(0xe5f2ff)
                };
                if side < 0. {
                    snowfall(ui, r, snow, prefs.reduced_motion);
                    tree(p, r.left_bottom() + vec2(108., -54.));
                }
                for i in 0..6 {
                    p.add(Shape::ellipse_filled(
                        pos2(c.x + side * i as f32 * r.width() / 10., r.bottom() + 12.),
                        vec2(r.width() / 6., 50. + (i % 3) as f32 * 13.),
                        snow,
                    ));
                }
            }
            Halloween => {
                let start = if side < 0. {
                    r.left_top()
                } else {
                    r.right_top()
                };
                let web = Stroke::new(1.0_f32, accent.gamma_multiply(0.55));
                for i in 0..5 {
                    let ray = |j: f32| vec2(-side * (j * 0.314).cos(), (j * 0.314).sin());
                    let d = if login { 110. } else { 30. };
                    p.line_segment([start, start + ray(i as f32) * d], web);
                    for k in 1..=4 {
                        let len = d * k as f32 / 4.;
                        p.line_segment(
                            [
                                start + ray(i as f32) * len,
                                start + ray(i as f32 + 1.) * len,
                            ],
                            web,
                        );
                    }
                }
                p.line_segment([a, a - vec2(2., 14.)], (3., rgb(0x548643)));
                for x in [-6., 0., 6.] {
                    p.add(Shape::ellipse_filled(
                        a + vec2(x, 0.),
                        vec2(8., 11.),
                        rgb(if x == 0. { 0xffab22 } else { 0xef7522 }),
                    ));
                }
                for x in [-5., 5.] {
                    p.circle_filled(a + vec2(x, -2.), 2., Color32::BLACK);
                }
                if !login && side > 0. && matches!(prefs.theme, Theme::Dracula | Theme::Alucard) {
                    portrait(p, c + vec2(285., 3.), 0.16, prefs.theme, false);
                }
            }
            March => {
                for j in -1i32..=1 {
                    let b = a + vec2(j as f32 * 19., -6. + j.abs() as f32 * 4.);
                    p.line_segment([b, a + vec2(0., 18.)], (2., rgb(0x209661)));
                    for x in [-4., 4., 0.] {
                        p.add(Shape::ellipse_filled(
                            b + vec2(x, -x.abs()),
                            vec2(4., 7.),
                            rgb(if x == 0. { 0xf74686 } else { 0xff91b7 }),
                        ));
                    }
                }
            }
            Russia | Unity | February => {
                for (i, color) in [0xffffff, 0x164bbe, 0xd62436].into_iter().enumerate() {
                    p.rect_filled(
                        Rect::from_min_size(a + vec2(-19., i as f32 * 8. - 12.), vec2(38., 8.)),
                        0.,
                        rgb(color),
                    );
                }
                if h == February {
                    let b = a + vec2(side * 50., 0.);
                    for x in [-7., 6.] {
                        p.line_segment([b + vec2(x, -15.), b + vec2(x, 0.)], (8., accent));
                        p.circle_filled(b + vec2(x + 4., -1.), 4., accent);
                        p.line_segment(
                            [b + vec2(x - 4., -11.), b + vec2(x + 4., -11.)],
                            (2., Color32::WHITE),
                        );
                    }
                    p.rect_filled(
                        Rect::from_center_size(b + vec2(0., 8.), vec2(34., 16.)),
                        2.,
                        rgb(0xda3358),
                    );
                    p.line_segment([b, b + vec2(0., 16.)], (5., rgb(0xffca47)));
                }
            }
            Victory if side < 0. => {
                for i in -2..=2 {
                    let y = i as f32 * 3.;
                    p.line_segment(
                        [a + vec2(-30., y + 6.), a + vec2(30., y - 6.)],
                        (
                            3.2,
                            if i % 2 == 0 {
                                Color32::BLACK
                            } else {
                                rgb(0xff9020)
                            },
                        ),
                    );
                }
            }
            Victory => {
                // Dove emblem from the official Волонтёры Победы anniversary logo (logo-blue.svg).
                let id = Id::new("victory-dove");
                let texture = ui
                    .ctx()
                    .data(|d| d.get_temp::<TextureHandle>(id))
                    .unwrap_or_else(|| {
                        let t = ui.ctx().load_texture(
                            "dove",
                            ColorImage::from_rgba_unmultiplied(
                                [128, 128],
                                include_bytes!("victory.rgba"),
                            ),
                            TextureOptions::LINEAR,
                        );
                        ui.ctx().data_mut(|d| d.insert_temp(id, t.clone()));
                        t
                    });
                p.circle_filled(a, 18., rgb(0x387eba));
                p.image(
                    texture.id(),
                    Rect::from_center_size(a, Vec2::splat(38.)),
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
            _ => {}
        }
    }
}

#[test]
fn inclusive_dates_and_languages() {
    for l in Language::ALL {
        let mut d = NaiveDate::from_ymd_opt(2028, 1, 1).unwrap();
        while d.year() == 2028 {
            let expected = match d.month() * 100 + d.day() {
                101..=131 | 1201..=1231 => Some(Winter),
                303..=312 => Some(March),
                401 => Some(April),
                1015..=1103 => Some(Halloween),
                _ if l != Language::Russian => None,
                219..=226 => Some(February),
                501..=512 => Some(Victory),
                612 => Some(Russia),
                1104 => Some(Unity),
                _ => None,
            };
            assert_eq!(holiday(d, l), expected, "{d} {l:?}");
            d = d.succ_opt().unwrap();
        }
    }
}

#[test]
fn holiday_art_renders_on_both_screens() {
    let ctx = Context::default();
    for h in [
        Winter, Halloween, March, April, Victory, February, Russia, Unity,
    ] {
        for login in [true, false] {
            let frame = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1152., 520.))),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        draw(
                            ui,
                            Preferences {
                                theme: Theme::Dracula,
                                ..Preferences::default()
                            },
                            h,
                            login,
                        );
                    });
                },
            );
            let greeting = h.greeting(Language::Russian);
            assert!(greeting.starts_with("Поздравляем Вас с "));
            let visible = frame
                .shapes
                .iter()
                .any(|item| matches!(&item.shape, Shape::Text(t) if t.galley.text() == greeting));
            assert_eq!(visible, login, "{h:?}");
            assert!(
                !ctx.tessellate(frame.shapes, frame.pixels_per_point)
                    .is_empty()
            );
        }
    }
}

#[test]
fn login_portraits_only_appear_at_halloween() {
    let ctx = Context::default();
    for theme in Theme::ALL {
        for holiday in [
            None,
            Some(Winter),
            Some(Halloween),
            Some(March),
            Some(April),
            Some(Victory),
            Some(February),
            Some(Russia),
            Some(Unity),
        ] {
            let frame = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(940., 480.))),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        login_background(
                            ui,
                            Preferences {
                                theme,
                                ..Preferences::default()
                            },
                            holiday,
                        );
                    });
                },
            );
            let moons: Vec<_> = frame
                .shapes
                .iter()
                .filter_map(|item| match &item.shape {
                    Shape::Circle(circle)
                        if circle.fill == rgb(0x75619d) || circle.fill == rgb(0xf1dfae) =>
                    {
                        Some(circle)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                moons.len(),
                usize::from(
                    holiday == Some(Halloween) && matches!(theme, Theme::Dracula | Theme::Alucard)
                )
            );
            for moon in moons {
                assert!(moon.center.x - moon.radius > 470. + 210.);
                assert!(moon.center.x + moon.radius < 940.);
                assert_eq!(
                    moon.fill,
                    if theme == Theme::Dracula {
                        rgb(0x75619d)
                    } else {
                        rgb(0xf1dfae)
                    }
                );
            }
        }
    }
}

#[test]
fn snow_paths_are_stable_between_frames_and_vary_by_seed() {
    let r = Rect::from_min_size(pos2(20., 12.), vec2(1080., 600.));
    let a = flake(42, 3, 1., r);
    assert_eq!(a, flake(42, 3, 1., r));
    assert_ne!(a, flake(43, 3, 1., r));
    assert!(a.0.distance(flake(42, 3, 1.05, r).0) < 4.);
    for i in 0..100 {
        let (point, _) = flake(42, i, 86400., r);
        assert!(r.expand(4.).contains(point));
    }
}

#[test]
fn reduced_motion_keeps_snow_in_place() {
    let ctx = Context::default();
    let positions = |time| {
        let frame = ctx.run(
            RawInput {
                time: Some(time),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default()
                    .show(ctx, |ui| snowfall(ui, ui.max_rect(), Color32::WHITE, true));
            },
        );
        frame
            .shapes
            .iter()
            .filter_map(|item| match &item.shape {
                Shape::Circle(circle) => Some(circle.center),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let initial = positions(0.);
    assert!(!initial.is_empty());
    assert_eq!(initial, positions(10.));
}
