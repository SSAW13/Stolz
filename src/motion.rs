use crate::preferences::Preferences;
use eframe::egui::{self, Context, Id, Pos2};

const OPEN_DURATION: f64 = 0.24;
const CLOSE_DURATION: f64 = 0.16;

#[derive(Clone, Copy)]
struct Closing {
    started_at: f64,
    from: f32,
}

#[derive(Clone, Copy)]
struct DialogMotion {
    origin: Pos2,
    opened_at: f64,
    closing: Option<Closing>,
}

impl DialogMotion {
    fn progress(self, time: f64) -> f32 {
        if let Some(closing) = self.closing {
            let elapsed = ((time - closing.started_at) / CLOSE_DURATION).clamp(0.0, 1.0) as f32;
            closing.from * (1.0 - elapsed * elapsed)
        } else {
            let elapsed = ((time - self.opened_at) / OPEN_DURATION).clamp(0.0, 1.0) as f32;
            1.0 - (1.0 - elapsed).powi(3)
        }
    }
}

pub struct DialogFrame {
    pub offset: egui::Vec2,
    pub opacity: f32,
    pub closing: bool,
}

fn motion_id(dialog: &'static str) -> Id {
    Id::new(dialog).with("motion")
}

pub fn open(ctx: &Context, dialog: &'static str, origin: Pos2) {
    if Preferences::current(ctx).reduced_motion {
        ctx.request_repaint();
        return;
    }
    let opened_at = ctx.input(|input| input.time);
    ctx.data_mut(|data| {
        data.insert_temp(
            motion_id(dialog),
            DialogMotion {
                origin,
                opened_at,
                closing: None,
            },
        );
    });
    ctx.request_repaint();
}

pub fn frame(ctx: &Context, dialog: &'static str) -> DialogFrame {
    let state = ctx.data(|data| data.get_temp::<DialogMotion>(motion_id(dialog)));
    let Some(state) = state else {
        return DialogFrame {
            offset: egui::Vec2::ZERO,
            opacity: 1.0,
            closing: false,
        };
    };
    let opacity = state.progress(ctx.input(|input| input.time));
    let closing = state.closing.is_some();
    if opacity < 1.0 || closing {
        ctx.request_repaint();
    }
    let bounds = ctx.content_rect();
    DialogFrame {
        offset: (state.origin.clamp(bounds.min, bounds.max) - bounds.center()) * (1.0 - opacity),
        opacity,
        closing,
    }
}

/// Returns true once the dialog can be removed from the app state.
pub fn dismiss(ctx: &Context, dialog: &'static str, requested: bool) -> bool {
    let id = motion_id(dialog);
    if Preferences::current(ctx).reduced_motion {
        // The user can enable reduced motion while the settings dialog is open.
        ctx.data_mut(|data| data.remove::<DialogMotion>(id));
        return requested;
    }
    let now = ctx.input(|input| input.time);
    let (finished, animating) = ctx.data_mut(|data| {
        let Some(mut state) = data.get_temp::<DialogMotion>(id) else {
            return (requested, false);
        };
        let progress = state.progress(now);
        if state.closing.is_some() {
            if progress <= 0.0 {
                data.remove::<DialogMotion>(id);
                return (true, false);
            }
            return (false, true);
        }
        if requested {
            state.closing = Some(Closing {
                started_at: now,
                from: progress,
            });
            data.insert_temp(id, state);
            return (false, true);
        }
        (false, false)
    });
    if animating {
        ctx.request_repaint();
    }
    finished
}

#[test]
fn reduced_motion_opens_and_closes_without_transitions() {
    let ctx = Context::default();
    let reduced = Preferences {
        reduced_motion: true,
        ..Preferences::default()
    };
    open(&ctx, "settings", Pos2::ZERO);
    reduced.install(&ctx);
    assert!(!dismiss(&ctx, "settings", false));
    assert_eq!(frame(&ctx, "settings").opacity, 1.0);
    open(&ctx, "task", Pos2::ZERO);
    assert_eq!(frame(&ctx, "task").offset, egui::Vec2::ZERO);
    assert_eq!(frame(&ctx, "task").opacity, 1.0);
    assert!(dismiss(&ctx, "task", true));
    assert_eq!(ctx.style().animation_time, 0.0);
    Preferences::default().install(&ctx);
    assert!(ctx.style().animation_time > 0.0);
}
