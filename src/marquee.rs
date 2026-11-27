//! A widget that scrolls its content horizontally, pixel by pixel, when the content
//! is wider than the space available.
//!
//! - Content that fits is drawn as-is, with no animation and no redraws.
//! - Content that doesn't fit is clipped to `max_width` and scrolls left, followed by
//!   a second copy after `gap` pixels, so the loop is seamless. Each loop starts with
//!   a pause (`hold`) so the beginning can be read.
//! - The widget drives its own animation by asking for redraws, so the app doesn't
//!   need a timer subscription or a message per frame.

use std::time::Duration;

use cosmic::iced::advanced::widget::{Tree, tree};
use cosmic::iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, renderer};
use cosmic::iced::time::Instant;
use cosmic::iced::{Element, Event, Length, Rectangle, Size, Vector, window};

/// Time between animation frames: ~30 fps is smooth for slow text and keeps the
/// panel's CPU/GPU use low.
const FRAME_INTERVAL: Duration = Duration::from_millis(33);

pub struct Marquee<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    max_width: f32,
    /// Blank space between the end of the content and the start of its repeat.
    gap: f32,
    /// Scroll speed in pixels per second.
    speed: f32,
    /// Pause at the start of every loop.
    hold: Duration,
    /// Whether to move at all (e.g. `false` while playback is paused).
    animate: bool,
    /// When this changes (e.g. a new track), the scroll restarts from the beginning.
    reset_key: u64,
}

impl<'a, Message, Theme, Renderer> Marquee<'a, Message, Theme, Renderer> {
    pub fn new(content: impl Into<Element<'a, Message, Theme, Renderer>>, max_width: f32) -> Self {
        Self {
            content: content.into(),
            max_width,
            gap: 48.0,
            speed: 30.0,
            hold: Duration::from_secs(2),
            animate: true,
            reset_key: 0,
        }
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    pub fn speed(mut self, pixels_per_second: f32) -> Self {
        self.speed = pixels_per_second;
        self
    }

    pub fn hold(mut self, hold: Duration) -> Self {
        self.hold = hold;
        self
    }

    pub fn animate(mut self, animate: bool) -> Self {
        self.animate = animate;
        self
    }

    pub fn reset_key(mut self, key: u64) -> Self {
        self.reset_key = key;
        self
    }
}

/// Animation progress, kept by iced between frames (the widget struct itself is
/// rebuilt on every `view()`, so it can't hold anything long-lived).
#[derive(Default)]
struct State {
    /// Time spent scrolling, excluding pauses.
    elapsed: Duration,
    /// Time of the previous frame, while animating.
    last_frame: Option<Instant>,
    reset_key: u64,
}

/// How far (in pixels) the content has scrolled after `elapsed` time spent animating.
///
/// One loop = `hold` standing still, then moving `loop_width` pixels at `speed`,
/// which lands exactly where the next copy started, so wrapping back to 0 is invisible.
pub fn scroll_offset(elapsed: Duration, loop_width: f32, speed: f32, hold: Duration) -> f32 {
    if loop_width <= 0.0 || speed <= 0.0 {
        return 0.0;
    }
    let cycle = hold.as_secs_f32() + loop_width / speed;
    let t = elapsed.as_secs_f32() % cycle;
    ((t - hold.as_secs_f32()) * speed).clamp(0.0, loop_width)
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for Marquee<'_, Message, Theme, Renderer>
where
    Renderer: renderer::Renderer,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State { reset_key: self.reset_key, ..State::default() })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        // Let the content be as wide as it wants, so we learn its natural width…
        let unbounded = layout::Limits::new(Size::ZERO, Size::new(f32::INFINITY, limits.max().height));
        let content = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, &unbounded);

        // …but take up no more than `max_width` ourselves.
        let size = Size::new(content.size().width.min(self.max_width), content.size().height);
        layout::Node::with_children(limits.resolve(Length::Shrink, Length::Shrink, size), vec![content])
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            return;
        };
        let state = tree.state.downcast_mut::<State>();

        if state.reset_key != self.reset_key {
            *state = State { reset_key: self.reset_key, ..State::default() };
        }

        let overflowing = content_width(layout) > layout.bounds().width;
        if !(self.animate && overflowing) {
            // Paused (or nothing to scroll): stop requesting frames, keep the position.
            state.last_frame = None;
            return;
        }

        if let Some(last) = state.last_frame {
            state.elapsed += now.saturating_duration_since(last);
        }
        state.last_frame = Some(*now);
        shell.request_redraw_at(*now + FRAME_INTERVAL);
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let content_layout = layout.children().next().expect("Marquee always has one child");
        let content = self.content.as_widget();
        let content_tree = &tree.children[0];
        let width = content_layout.bounds().width;

        if width <= bounds.width {
            content.draw(content_tree, renderer, theme, style, content_layout, cursor, viewport);
            return;
        }

        let state = tree.state.downcast_ref::<State>();
        let loop_width = width + self.gap;
        let offset = scroll_offset(state.elapsed, loop_width, self.speed, self.hold);

        // Clip to our bounds, then draw the content twice: scrolled left by `offset`,
        // and again one loop width later so its start follows the first copy's end.
        renderer.with_layer(bounds, |renderer| {
            for shift in [-offset, loop_width - offset] {
                renderer.with_translation(Vector::new(shift, 0.0), |renderer| {
                    // INFINITE viewport: clipping is done by the layer above, not the text.
                    content.draw(content_tree, renderer, theme, style, content_layout, cursor, &Rectangle::INFINITE);
                });
            }
        });
    }
}

fn content_width(layout: Layout<'_>) -> f32 {
    layout.children().next().map_or(0.0, |child| child.bounds().width)
}

impl<'a, Message, Theme, Renderer> From<Marquee<'a, Message, Theme, Renderer>> for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: renderer::Renderer + 'a,
{
    fn from(marquee: Marquee<'a, Message, Theme, Renderer>) -> Self {
        Element::new(marquee)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOLD: Duration = Duration::from_secs(2);

    fn offset_at(seconds: f32) -> f32 {
        // 300px loop at 30px/s: 2s hold + 10s moving = 12s cycle.
        scroll_offset(Duration::from_secs_f32(seconds), 300.0, 30.0, HOLD)
    }

    #[test]
    fn holds_still_at_the_start_of_each_loop() {
        assert_eq!(offset_at(0.0), 0.0);
        assert_eq!(offset_at(1.9), 0.0);
        assert_eq!(offset_at(12.5), 0.0); // second loop's hold
    }

    #[test]
    fn moves_at_constant_speed_after_the_hold() {
        assert!((offset_at(3.0) - 30.0).abs() < 0.01);
        assert!((offset_at(7.0) - 150.0).abs() < 0.01);
    }

    #[test]
    fn degenerate_inputs_do_not_scroll() {
        assert_eq!(scroll_offset(Duration::from_secs(5), 0.0, 30.0, HOLD), 0.0);
        assert_eq!(scroll_offset(Duration::from_secs(5), 300.0, 0.0, HOLD), 0.0);
    }
}
