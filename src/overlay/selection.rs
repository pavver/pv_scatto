//! The selection model of the overlay: drawing, adjusting and confirming a rectangle of image
//! pixels. It is pure: the overlay turns pointer and key events into [`Input`]s in pixels, and
//! the model answers with the next [`Step`].

use crate::geometry::{Corner, Edge, Pixel, PixelRect, Size};

/// A resize handle: a corner moves two sides, a side handle one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Corner(Corner),
    Side(Edge),
}

/// What a press inside or on the border of the selection takes hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    Handle(Handle),
    /// The inside: dragging moves the whole selection.
    Body,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// A keyboard command of the overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Arrows move the selection by one pixel; with `resize` they move the active corner.
    Arrow { direction: Direction, resize: bool },
    /// Tab: the next corner clockwise becomes the active one.
    NextCorner,
    /// Ctrl+Z: discard the selection to draw again.
    Undo,
    /// Enter: take the selection.
    Confirm,
    /// Esc: cancel the whole capture.
    Cancel,
}

/// One event for the model, with positions already in image pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// The primary button went down; `grab` is what the press hit on the current selection.
    Press {
        at: Pixel,
        grab: Option<Grab>,
    },
    Move(Pixel),
    /// The primary button went up.
    Release,
    DoubleClick(Pixel),
    SecondaryClick,
    Key(Key),
}

/// What the overlay does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Continue,
    Confirm(PixelRect),
    Cancel,
}

/// A finished selection and the corner that Shift+arrows move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Chosen {
    rect: PixelRect,
    corner: Corner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Empty,
    /// The button is down and the pointer has not left the pixel yet; `kept` is the selection
    /// a plain click leaves in place.
    Pressed {
        anchor: Pixel,
        kept: Option<Chosen>,
    },
    Drawing {
        anchor: Pixel,
        current: Pixel,
    },
    Chosen(Chosen),
    /// A handle or the inside is being dragged; `rect` is the result so far.
    Adjusting {
        from: Chosen,
        grab: Grab,
        start: Pixel,
        /// Where the pointer is now.
        last: Pixel,
        rect: PixelRect,
    },
}

/// What releasing the button after drawing a selection does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OnRelease {
    /// Takes the selection at once.
    #[default]
    Capture,
    /// Leaves it to adjust and confirm.
    Adjust,
}

/// A drawn selection under this many pixels both ways is a click that slipped, not a selection,
/// when the release takes it.
const SLIPPED_CLICK: u32 = 4;

/// How a selection starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Empty, for the user to draw; then as the release says.
    Draw(OnRelease),
    /// A frame of this size, centred, for the user to position.
    Fixed(Size),
}

/// Whether the user draws the selection or positions a frame of a given size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Drawn(OnRelease),
    /// The frame is always there: it cannot be discarded, and a press outside moves it.
    Fixed,
}

/// The selection on an image of a known size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    bounds: Size,
    kind: Kind,
    state: State,
}

impl Selection {
    pub fn new(bounds: Size, start: Start) -> Self {
        match start {
            Start::Draw(on_release) => Self {
                bounds,
                kind: Kind::Drawn(on_release),
                state: State::Empty,
            },
            Start::Fixed(size) => Self::fixed(bounds, size),
        }
    }

    /// A frame of `size`, cut to the image, centred and ready to take; the user moves it.
    fn fixed(bounds: Size, size: Size) -> Self {
        let (width, height) = (
            size.width().min(bounds.width()),
            size.height().min(bounds.height()),
        );
        let left = (bounds.width() - width) / 2;
        let top = (bounds.height() - height) / 2;
        let rect = PixelRect::spanning(
            Pixel { x: left, y: top },
            Pixel {
                x: left + width - 1,
                y: top + height - 1,
            },
        );
        Self {
            bounds,
            kind: Kind::Fixed,
            state: State::Chosen(Chosen {
                rect,
                corner: Corner::BottomRight,
            }),
        }
    }

    /// The rectangle on screen now, if any: while drawing, adjusting, or done.
    pub fn rect(&self) -> Option<PixelRect> {
        match self.state {
            State::Empty => None,
            State::Pressed { kept, .. } => kept.map(|chosen| chosen.rect),
            State::Drawing { anchor, current } => Some(PixelRect::spanning(anchor, current)),
            State::Chosen(chosen) => Some(chosen.rect),
            State::Adjusting { rect, .. } => Some(rect),
        }
    }

    /// The corner Shift+arrows move, once a selection is finished.
    pub fn active_corner(&self) -> Option<Corner> {
        match self.state {
            State::Chosen(chosen) => Some(chosen.corner),
            _ => None,
        }
    }

    /// Applies one input and says what the overlay does next.
    pub fn apply(&mut self, input: Input) -> Step {
        match input {
            Input::Key(key) => return self.key(key),
            Input::SecondaryClick => return self.secondary_click(),
            Input::DoubleClick(at) => return self.double_click(at),
            Input::Press { at, grab } => self.press(at, grab),
            Input::Move(to) => self.move_to(to),
            Input::Release => return self.release(),
        }
        Step::Continue
    }

    fn key(&mut self, key: Key) -> Step {
        if key == Key::Cancel {
            return Step::Cancel;
        }
        if key == Key::Undo {
            if matches!(self.kind, Kind::Drawn(_)) {
                self.state = State::Empty;
            }
            return Step::Continue;
        }
        let State::Chosen(chosen) = &mut self.state else {
            return Step::Continue;
        };
        match key {
            Key::Confirm => return Step::Confirm(chosen.rect),
            Key::NextCorner => chosen.corner = chosen.corner.next(),
            Key::Arrow { direction, resize } => {
                chosen.rect = nudged(*chosen, direction, resize, self.bounds);
            }
            Key::Undo | Key::Cancel => {}
        }
        Step::Continue
    }

    /// A right click discards the selection; with nothing to discard, or a fixed frame, it
    /// cancels the capture.
    fn secondary_click(&mut self) -> Step {
        if self.rect().is_none() || self.kind == Kind::Fixed {
            return Step::Cancel;
        }
        self.state = State::Empty;
        Step::Continue
    }

    fn double_click(&self, at: Pixel) -> Step {
        match self.state {
            State::Chosen(chosen) if chosen.rect.contains(at) => Step::Confirm(chosen.rect),
            _ => Step::Continue,
        }
    }

    fn press(&mut self, at: Pixel, grab: Option<Grab>) {
        self.state = match (self.state, grab) {
            (State::Empty, _) => State::Pressed {
                anchor: at,
                kept: None,
            },
            (State::Chosen(from), Some(grab)) => State::Adjusting {
                from,
                grab,
                start: at,
                last: at,
                rect: from.rect,
            },
            (State::Chosen(from), None) if self.kind == Kind::Fixed => {
                let rect = centred(from.rect, at, self.bounds);
                State::Adjusting {
                    from: Chosen { rect, ..from },
                    grab: Grab::Body,
                    start: at,
                    last: at,
                    rect,
                }
            }
            (State::Chosen(kept), None) => State::Pressed {
                anchor: at,
                kept: Some(kept),
            },
            (pressed, _) => pressed,
        };
    }

    fn move_to(&mut self, to: Pixel) {
        match &mut self.state {
            State::Pressed { anchor, .. } if *anchor != to => {
                self.state = State::Drawing {
                    anchor: *anchor,
                    current: to,
                };
            }
            State::Drawing { current, .. } => *current = to,
            State::Adjusting {
                from,
                grab,
                start,
                last,
                rect,
            } => {
                *last = to;
                *rect = adjusted(from.rect, *grab, *start, to, self.bounds);
            }
            _ => {}
        }
    }

    /// Ends a press: finishes the drawing or the adjusting.
    fn release(&mut self) -> Step {
        if let State::Drawing { anchor, current } = self.state {
            return self.finish_drawing(anchor, current);
        }
        self.state = match self.state {
            State::Pressed { kept, .. } => kept.map_or(State::Empty, State::Chosen),
            State::Adjusting {
                from,
                grab,
                last,
                rect,
                ..
            } => State::Chosen(Chosen {
                rect,
                // A dragged corner, wherever it ended up, is the one Shift+arrows move next.
                corner: match grab {
                    Grab::Handle(Handle::Corner(_)) => rect.nearest_corner(last),
                    _ => from.corner,
                },
            }),
            other => other,
        };
        Step::Continue
    }

    /// Ends drawing from `anchor` to `current`: a selection taken on release is confirmed, and
    /// one too small to mean it is dropped.
    fn finish_drawing(&mut self, anchor: Pixel, current: Pixel) -> Step {
        let rect = PixelRect::spanning(anchor, current);
        let slipped = rect.width() < SLIPPED_CLICK && rect.height() < SLIPPED_CLICK;
        let chosen = State::Chosen(Chosen {
            rect,
            corner: rect.nearest_corner(current),
        });
        let (state, step) = match self.kind {
            Kind::Drawn(OnRelease::Capture) if slipped => (State::Empty, Step::Continue),
            Kind::Drawn(OnRelease::Capture) => (chosen, Step::Confirm(rect)),
            Kind::Drawn(OnRelease::Adjust) | Kind::Fixed => (chosen, Step::Continue),
        };
        self.state = state;
        step
    }
}

/// The selection after one arrow key: moved by a pixel, or with its active corner moved.
fn nudged(chosen: Chosen, direction: Direction, resize: bool, bounds: Size) -> PixelRect {
    let (dx, dy) = match direction {
        Direction::Left => (-1, 0),
        Direction::Right => (1, 0),
        Direction::Up => (0, -1),
        Direction::Down => (0, 1),
    };
    if !resize {
        return chosen.rect.translated(dx, dy, bounds);
    }
    let edge = if dx == 0 {
        chosen.corner.y_edge()
    } else {
        chosen.corner.x_edge()
    };
    chosen.rect.edge_moved(edge, dx + dy, bounds)
}

/// `rect` moved so its centre is at `at`, stopped at the sides of an image of `bounds`.
fn centred(rect: PixelRect, at: Pixel, bounds: Size) -> PixelRect {
    let centre = |start: u32, length: u32| i64::from(start) + i64::from(length / 2);
    rect.translated(
        i64::from(at.x) - centre(rect.left(), rect.width()),
        i64::from(at.y) - centre(rect.top(), rect.height()),
        bounds,
    )
}

/// `rect` after dragging `grab` from `start` to `to`.
fn adjusted(rect: PixelRect, grab: Grab, start: Pixel, to: Pixel, bounds: Size) -> PixelRect {
    match grab {
        Grab::Body => rect.translated(
            i64::from(to.x) - i64::from(start.x),
            i64::from(to.y) - i64::from(start.y),
            bounds,
        ),
        Grab::Handle(handle) => resized(rect, handle, to),
    }
}

/// `rect` with the sides `handle` holds moved to `to`; dragged past the opposite side it flips.
fn resized(rect: PixelRect, handle: Handle, to: Pixel) -> PixelRect {
    let (x_edge, y_edge) = match handle {
        Handle::Corner(corner) => (Some(corner.x_edge()), Some(corner.y_edge())),
        Handle::Side(edge @ (Edge::Left | Edge::Right)) => (Some(edge), None),
        Handle::Side(edge) => (None, Some(edge)),
    };
    let (x0, x1) = span(x_edge, Edge::Left, (rect.left(), rect.right()), to.x);
    let (y0, y1) = span(y_edge, Edge::Top, (rect.top(), rect.bottom()), to.y);
    PixelRect::spanning(Pixel { x: x0, y: y0 }, Pixel { x: x1, y: y1 })
}

/// One axis of a resize: the `(start, end)` span with the side `moved` set to `to`; `first` is
/// the side at the start of the axis.
fn span(moved: Option<Edge>, first: Edge, (start, end): (u32, u32), to: u32) -> (u32, u32) {
    match moved {
        Some(edge) if edge == first => (to, end),
        Some(_) => (start, to),
        None => (start, end),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{px, rect, size};

    fn bounds() -> Size {
        size(100, 80)
    }

    /// A press with nothing of a selection under it.
    fn press(x: u32, y: u32) -> Input {
        Input::Press {
            at: px(x, y),
            grab: None,
        }
    }

    fn key(key: Key) -> Input {
        Input::Key(key)
    }

    fn arrow(direction: Direction, resize: bool) -> Input {
        Input::Key(Key::Arrow { direction, resize })
    }

    fn run(selection: &mut Selection, inputs: &[Input]) -> Vec<Step> {
        inputs.iter().map(|input| selection.apply(*input)).collect()
    }

    /// A selection drawn from (10, 10) to (20, 15).
    fn drawn() -> Selection {
        let mut selection = Selection::new(bounds(), Start::Draw(OnRelease::Adjust));
        run(
            &mut selection,
            &[
                press(10, 10),
                Input::Move(px(15, 12)),
                Input::Move(px(20, 15)),
                Input::Release,
            ],
        );
        selection
    }

    #[test]
    fn dragging_draws_a_rectangle_through_both_end_pixels() {
        let selection = drawn();
        assert_eq!(selection.rect(), Some(rect((10, 10), (20, 15))));
        assert_eq!(selection.active_corner(), Some(Corner::BottomRight));
    }

    #[test]
    fn the_rectangle_follows_the_pointer_while_drawing() {
        let mut selection = Selection::new(bounds(), Start::Draw(OnRelease::Adjust));
        selection.apply(press(30, 30));
        selection.apply(Input::Move(px(25, 40)));
        assert_eq!(selection.rect(), Some(rect((25, 30), (30, 40))));
        assert_eq!(selection.active_corner(), None, "not finished yet");
        selection.apply(Input::Release);
        assert_eq!(selection.active_corner(), Some(Corner::BottomLeft));
    }

    #[test]
    fn a_click_without_moving_draws_nothing() {
        let mut selection = Selection::new(bounds(), Start::Draw(OnRelease::Adjust));
        run(
            &mut selection,
            &[press(5, 5), Input::Move(px(5, 5)), Input::Release],
        );
        assert_eq!(selection.rect(), None);
    }

    #[test]
    fn coming_back_to_the_start_pixel_selects_one_pixel() {
        let mut selection = Selection::new(bounds(), Start::Draw(OnRelease::Adjust));
        run(
            &mut selection,
            &[
                press(5, 5),
                Input::Move(px(6, 6)),
                Input::Move(px(5, 5)),
                Input::Release,
            ],
        );
        assert_eq!(selection.rect(), Some(rect((5, 5), (5, 5))));
    }

    fn instant() -> Selection {
        Selection::new(bounds(), Start::Draw(OnRelease::Capture))
    }

    #[test]
    fn capture_on_release_takes_the_drawn_rectangle_when_the_button_goes_up() {
        let steps = run(
            &mut instant(),
            &[press(10, 10), Input::Move(px(20, 15)), Input::Release],
        );
        let want = rect((10, 10), (20, 15));
        assert_eq!(steps.last(), Some(&Step::Confirm(want)));
        assert!(steps[..2].iter().all(|step| *step == Step::Continue));
    }

    #[test]
    fn capture_on_release_ignores_a_click_and_a_slipped_click() {
        let mut selection = instant();
        let click = [press(5, 5), Input::Release];
        let slipped = [press(5, 5), Input::Move(px(7, 6)), Input::Release];
        for inputs in [&click[..], &slipped[..]] {
            assert_eq!(run(&mut selection, inputs).last(), Some(&Step::Continue));
            assert_eq!(selection.rect(), None, "{inputs:?}");
        }
        let wide = [press(5, 5), Input::Move(px(8, 5)), Input::Release];
        assert_eq!(
            run(&mut selection, &wide).last(),
            Some(&Step::Confirm(rect((5, 5), (8, 5))))
        );
        let tall = [press(5, 5), Input::Move(px(5, 8)), Input::Release];
        assert_eq!(
            run(&mut selection, &tall).last(),
            Some(&Step::Confirm(rect((5, 5), (5, 8))))
        );
    }

    #[test]
    fn capture_on_release_keeps_the_selection_to_adjust_after_a_failed_delivery() {
        let mut selection = instant();
        run(
            &mut selection,
            &[press(10, 10), Input::Move(px(20, 15)), Input::Release],
        );
        assert_eq!(selection.rect(), Some(rect((10, 10), (20, 15))));
        let grab = Some(Grab::Body);
        let steps = run(
            &mut selection,
            &[
                Input::Press {
                    at: px(12, 12),
                    grab,
                },
                Input::Move(px(13, 12)),
                Input::Release,
                key(Key::Confirm),
            ],
        );
        let moved = rect((11, 10), (21, 15));
        assert_eq!(
            steps,
            [
                Step::Continue,
                Step::Continue,
                Step::Continue,
                Step::Confirm(moved)
            ]
        );
    }

    #[test]
    fn adjust_before_capture_waits_for_a_confirm_after_the_release() {
        let mut selection = Selection::new(bounds(), Start::Draw(OnRelease::Adjust));
        let steps = run(
            &mut selection,
            &[
                press(5, 5),
                Input::Move(px(7, 6)),
                Input::Release,
                key(Key::Confirm),
            ],
        );
        let want = rect((5, 5), (7, 6));
        assert_eq!(
            steps,
            [
                Step::Continue,
                Step::Continue,
                Step::Continue,
                Step::Confirm(want)
            ]
        );
    }

    #[test]
    fn a_click_outside_keeps_the_selection_but_a_drag_replaces_it() {
        let mut selection = drawn();
        run(&mut selection, &[press(50, 50), Input::Release]);
        assert_eq!(selection.rect(), Some(rect((10, 10), (20, 15))));
        run(
            &mut selection,
            &[press(50, 50), Input::Move(px(60, 55)), Input::Release],
        );
        assert_eq!(selection.rect(), Some(rect((50, 50), (60, 55))));
    }

    #[test]
    fn dragging_the_inside_moves_the_selection_within_the_image() {
        let mut selection = drawn();
        run(
            &mut selection,
            &[
                Input::Press {
                    at: px(12, 12),
                    grab: Some(Grab::Body),
                },
                Input::Move(px(17, 10)),
            ],
        );
        assert_eq!(selection.rect(), Some(rect((15, 8), (25, 13))));
        run(&mut selection, &[Input::Move(px(500, 500)), Input::Release]);
        assert_eq!(selection.rect(), Some(rect((89, 74), (99, 79))));
    }

    #[test]
    fn a_dragged_corner_becomes_the_active_one_even_after_a_flip() {
        let grab = |corner| Some(Grab::Handle(Handle::Corner(corner)));
        let mut selection = drawn();
        run(
            &mut selection,
            &[
                Input::Press {
                    at: px(10, 10),
                    grab: grab(Corner::TopLeft),
                },
                Input::Move(px(5, 5)),
                Input::Release,
            ],
        );
        assert_eq!(selection.active_corner(), Some(Corner::TopLeft));
        run(
            &mut selection,
            &[
                Input::Press {
                    at: px(5, 5),
                    grab: grab(Corner::TopLeft),
                },
                Input::Move(px(30, 30)),
                Input::Release,
            ],
        );
        assert_eq!(selection.rect(), Some(rect((20, 15), (30, 30))));
        assert_eq!(selection.active_corner(), Some(Corner::BottomRight));
    }

    #[test]
    fn a_corner_handle_moves_two_sides_and_may_flip() {
        let mut selection = drawn();
        run(
            &mut selection,
            &[
                Input::Press {
                    at: px(20, 15),
                    grab: Some(Grab::Handle(Handle::Corner(Corner::BottomRight))),
                },
                Input::Move(px(30, 25)),
            ],
        );
        assert_eq!(selection.rect(), Some(rect((10, 10), (30, 25))));
        run(&mut selection, &[Input::Move(px(5, 3)), Input::Release]);
        assert_eq!(selection.rect(), Some(rect((5, 3), (10, 10))));
    }

    #[test]
    fn a_side_handle_moves_one_side() {
        let mut selection = drawn();
        run(
            &mut selection,
            &[
                Input::Press {
                    at: px(10, 12),
                    grab: Some(Grab::Handle(Handle::Side(Edge::Left))),
                },
                Input::Move(px(4, 70)),
                Input::Release,
            ],
        );
        assert_eq!(selection.rect(), Some(rect((4, 10), (20, 15))));
        run(
            &mut selection,
            &[
                Input::Press {
                    at: px(12, 15),
                    grab: Some(Grab::Handle(Handle::Side(Edge::Bottom))),
                },
                Input::Move(px(90, 40)),
                Input::Release,
            ],
        );
        assert_eq!(selection.rect(), Some(rect((4, 10), (20, 40))));
        let top = Grab::Handle(Handle::Side(Edge::Top));
        let right = Grab::Handle(Handle::Side(Edge::Right));
        for (grab, to, want) in [
            (top, px(0, 2), rect((4, 2), (20, 40))),
            (right, px(33, 0), rect((4, 2), (33, 40))),
        ] {
            let at = px(12, 12);
            run(
                &mut selection,
                &[
                    Input::Press {
                        at,
                        grab: Some(grab),
                    },
                    Input::Move(to),
                    Input::Release,
                ],
            );
            assert_eq!(selection.rect(), Some(want));
        }
    }

    #[test]
    fn arrows_move_the_selection_by_one_pixel() {
        let mut selection = drawn();
        run(
            &mut selection,
            &[
                arrow(Direction::Right, false),
                arrow(Direction::Right, false),
                arrow(Direction::Up, false),
            ],
        );
        assert_eq!(selection.rect(), Some(rect((12, 9), (22, 14))));
        run(
            &mut selection,
            &[arrow(Direction::Left, false), arrow(Direction::Down, false)],
        );
        assert_eq!(selection.rect(), Some(rect((11, 10), (21, 15))));
    }

    #[test]
    fn shift_arrows_move_the_active_corner_and_tab_turns_it() {
        let mut selection = drawn();
        run(
            &mut selection,
            &[arrow(Direction::Right, true), arrow(Direction::Down, true)],
        );
        assert_eq!(selection.rect(), Some(rect((10, 10), (21, 16))));
        // Bottom-right, then bottom-left, then top-left.
        run(
            &mut selection,
            &[
                key(Key::NextCorner),
                key(Key::NextCorner),
                arrow(Direction::Left, true),
                arrow(Direction::Up, true),
            ],
        );
        assert_eq!(selection.active_corner(), Some(Corner::TopLeft));
        assert_eq!(selection.rect(), Some(rect((9, 9), (21, 16))));
    }

    #[test]
    fn shift_arrows_shrink_down_to_one_pixel_but_not_further() {
        let mut selection = drawn();
        let shrink = vec![arrow(Direction::Left, true); 30];
        run(&mut selection, &shrink);
        let flat = vec![arrow(Direction::Up, true); 30];
        run(&mut selection, &flat);
        assert_eq!(selection.rect(), Some(rect((10, 10), (10, 10))));
    }

    #[test]
    fn enter_confirms_a_finished_selection_only() {
        let mut empty = Selection::new(bounds(), Start::Draw(OnRelease::Adjust));
        assert_eq!(empty.apply(key(Key::Confirm)), Step::Continue);
        let mut selection = drawn();
        assert_eq!(
            selection.apply(key(Key::Confirm)),
            Step::Confirm(rect((10, 10), (20, 15)))
        );
    }

    #[test]
    fn a_double_click_inside_confirms() {
        let mut selection = drawn();
        assert_eq!(
            selection.apply(Input::DoubleClick(px(50, 50))),
            Step::Continue
        );
        assert_eq!(
            selection.apply(Input::DoubleClick(px(15, 12))),
            Step::Confirm(rect((10, 10), (20, 15)))
        );
    }

    #[test]
    fn escape_cancels_at_any_time() {
        assert_eq!(
            Selection::new(bounds(), Start::Draw(OnRelease::Adjust)).apply(key(Key::Cancel)),
            Step::Cancel
        );
        assert_eq!(drawn().apply(key(Key::Cancel)), Step::Cancel);
    }

    #[test]
    fn undo_and_right_click_discard_the_selection_then_right_click_cancels() {
        let mut selection = drawn();
        assert_eq!(selection.apply(key(Key::Undo)), Step::Continue);
        assert_eq!(selection.rect(), None);
        assert_eq!(selection.apply(key(Key::Undo)), Step::Continue);
        let mut selection = drawn();
        assert_eq!(selection.apply(Input::SecondaryClick), Step::Continue);
        assert_eq!(selection.rect(), None);
        assert_eq!(selection.apply(Input::SecondaryClick), Step::Cancel);
    }

    #[test]
    fn keys_wait_while_the_button_is_down() {
        let mut selection = Selection::new(bounds(), Start::Draw(OnRelease::Adjust));
        run(&mut selection, &[press(10, 10), Input::Move(px(20, 20))]);
        assert_eq!(selection.apply(key(Key::Confirm)), Step::Continue);
        selection.apply(arrow(Direction::Right, false));
        assert_eq!(selection.rect(), Some(rect((10, 10), (20, 20))));
    }

    #[test]
    fn a_second_press_while_pressed_changes_nothing() {
        let mut selection = drawn();
        selection.apply(Input::Press {
            at: px(12, 12),
            grab: Some(Grab::Body),
        });
        selection.apply(press(60, 60));
        selection.apply(Input::Move(px(13, 12)));
        assert_eq!(selection.rect(), Some(rect((11, 10), (21, 15))));
    }

    /// A 30x20 frame on the 100x80 image.
    fn frame() -> Selection {
        Selection::new(bounds(), Start::Fixed(size(30, 20)))
    }

    #[test]
    fn a_fixed_frame_starts_centred_and_ready_to_take() {
        let mut selection = frame();
        assert_eq!(selection.rect(), Some(rect((35, 30), (64, 49))));
        assert_eq!(selection.active_corner(), Some(Corner::BottomRight));
        assert_eq!(
            selection.apply(key(Key::Confirm)),
            Step::Confirm(rect((35, 30), (64, 49)))
        );
    }

    #[test]
    fn a_fixed_frame_larger_than_the_image_is_cut_to_it() {
        let selection = Selection::new(bounds(), Start::Fixed(size(200, 10)));
        assert_eq!(selection.rect(), Some(rect((0, 35), (99, 44))));
    }

    #[test]
    fn arrows_move_a_fixed_frame_and_shift_arrows_resize_it() {
        let mut selection = frame();
        run(
            &mut selection,
            &[
                arrow(Direction::Left, false),
                arrow(Direction::Right, true),
                arrow(Direction::Down, true),
            ],
        );
        assert_eq!(selection.rect(), Some(rect((34, 30), (64, 50))));
    }

    #[test]
    fn a_press_outside_a_fixed_frame_centres_it_there_and_a_drag_moves_it() {
        let mut selection = frame();
        selection.apply(press(80, 70));
        assert_eq!(selection.rect(), Some(rect((65, 60), (94, 79))));
        selection.apply(Input::Move(px(70, 70)));
        selection.apply(Input::Release);
        assert_eq!(selection.rect(), Some(rect((55, 60), (84, 79))));
        assert_eq!(selection.active_corner(), Some(Corner::BottomRight));
    }

    #[test]
    fn a_fixed_frame_stays_inside_the_image_when_centred_at_its_edge() {
        let mut selection = frame();
        selection.apply(press(2, 1));
        selection.apply(Input::Release);
        assert_eq!(selection.rect(), Some(rect((0, 0), (29, 19))));
    }

    #[test]
    fn a_fixed_frame_cannot_be_discarded_so_a_right_click_cancels() {
        let mut selection = frame();
        assert_eq!(selection.apply(key(Key::Undo)), Step::Continue);
        assert_eq!(selection.rect(), Some(rect((35, 30), (64, 49))));
        assert_eq!(selection.apply(Input::SecondaryClick), Step::Cancel);
    }
}
