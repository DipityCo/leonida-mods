//! Per-frame overlay drawing through VISE's HUD API (`"overlay_draw"`).
//!
//! [`HudPlugin::hud`](crate::HudPlugin::hud) runs on the overlay render thread and
//! draws into a [`Hud`], which records commands. The recording is then
//! replayed to VISE, and kept: if the plugin is busy in a tick when the next
//! frame is drawn, the last recording is replayed instead of blocking the
//! render thread.

use crate::sys;

/// RGBA, each channel 0.0..=1.0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    #[must_use]
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const WHITE: Self = Self::rgba(1.0, 1.0, 1.0, 1.0);
}

/// A rectangle in pixels, `x` and `y` being its top left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// The radius of its corners.
    pub rounding: f32,
}

impl Rect {
    /// With square corners.
    #[must_use]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
            rounding: 0.0,
        }
    }

    /// With corners of this radius.
    #[must_use]
    pub const fn rounded(self, rounding: f32) -> Self {
        Self { rounding, ..self }
    }
}

/// Which way text runs from the point it is drawn at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

impl TextAlign {
    fn raw(self) -> i32 {
        match self {
            Self::Left => sys::VISE_TEXT_ALIGN_LEFT,
            Self::Center => sys::VISE_TEXT_ALIGN_CENTER,
            Self::Right => sys::VISE_TEXT_ALIGN_RIGHT,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Cmd {
    Rect {
        rect: Rect,
        color: Color,
    },
    Outline {
        rect: Rect,
        color: Color,
        thickness: f32,
    },
    Text {
        at: (f32, f32),
        text: String,
        scale: f32,
        color: Color,
        align: TextAlign,
    },
}

/// Drawing surface for one frame. Pixels, origin top-left.
#[derive(Debug)]
pub struct Hud<'a> {
    api: &'a sys::vise_draw_api_v1,
    cmds: &'a mut Vec<Cmd>,
}

impl<'a> Hud<'a> {
    pub(crate) fn new(api: &'a sys::vise_draw_api_v1, cmds: &'a mut Vec<Cmd>) -> Self {
        Self { api, cmds }
    }

    /// Viewport `(width, height)` in pixels.
    #[must_use]
    pub fn viewport(&self) -> (f32, f32) {
        (self.api.viewport_width, self.api.viewport_height)
    }

    /// Fills `rect`.
    pub fn rect(&mut self, rect: Rect, color: Color) {
        self.cmds.push(Cmd::Rect { rect, color });
    }

    /// Draws the edge of `rect`, `thickness` pixels wide.
    pub fn outline(&mut self, rect: Rect, color: Color, thickness: f32) {
        self.cmds.push(Cmd::Outline {
            rect,
            color,
            thickness,
        });
    }

    /// Text in the overlay's default font, at the point `(x, y)`; `scale` 1.0
    /// is its normal size.
    pub fn text(&mut self, at: (f32, f32), text: &str, scale: f32, color: Color, align: TextAlign) {
        self.cmds.push(Cmd::Text {
            at,
            text: text.to_owned(),
            scale,
            color,
            align,
        });
    }

    /// `(width, height)` of `text` at `scale`; `None` if this host cannot
    /// measure text.
    #[must_use]
    pub fn measure(&self, text: &str, scale: f32) -> Option<(f32, f32)> {
        let measure = self.api.measure_text?;
        let (mut w, mut h) = (0.0, 0.0);
        // SAFETY: `ctx` belongs to this table, which VISE keeps valid for the
        // callback; the view and out-pointers outlive the call.
        unsafe {
            measure(
                self.api.ctx,
                sys::vise_str_view_t::from_str(text),
                scale,
                &mut w,
                &mut h,
            )
        };
        Some((w, h))
    }
}

/// Whether `api` has every function [`replay`] uses.
pub(crate) fn usable(api: &sys::vise_draw_api_v1) -> bool {
    api.draw_rect.is_some() && api.draw_rect_outline.is_some() && api.draw_text.is_some()
}

/// Sends recorded commands to VISE. `api` must be [`usable`].
pub(crate) fn replay(api: &sys::vise_draw_api_v1, cmds: &[Cmd]) {
    let (Some(rect), Some(outline), Some(text)) =
        (api.draw_rect, api.draw_rect_outline, api.draw_text)
    else {
        return;
    };
    let ctx = api.ctx;
    for cmd in cmds {
        match cmd {
            &Cmd::Rect { rect: r, color: c } => {
                // SAFETY: `ctx` belongs to this table, which VISE keeps valid
                // for the callback.
                unsafe {
                    rect(
                        ctx, r.x, r.y, r.width, r.height, c.r, c.g, c.b, c.a, r.rounding,
                    )
                }
            }
            &Cmd::Outline {
                rect: r,
                color: c,
                thickness,
            } => {
                // SAFETY: as above.
                unsafe {
                    outline(
                        ctx, r.x, r.y, r.width, r.height, c.r, c.g, c.b, c.a, r.rounding, thickness,
                    )
                }
            }
            Cmd::Text {
                at: (x, y),
                text: s,
                scale,
                color: c,
                align,
            } => {
                let view = sys::vise_str_view_t::from_str(s);
                // SAFETY: as above; `view` borrows `s`, which outlives the call.
                unsafe { text(ctx, *x, *y, view, *scale, c.r, c.g, c.b, c.a, align.raw()) }
            }
        }
    }
}
