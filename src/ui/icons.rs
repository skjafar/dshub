//! Interface icons from the bundled Phosphor icon font, so symbols share one
//! size, weight and baseline instead of mixing glyphs from fallback fonts.
//! Jog arrows come from [`arrow`].
use crate::model::Direction;
use egui_phosphor::regular;
pub use egui_phosphor::regular::{
    ARROW_DOWN as MOVE_DOWN, ARROW_UP as MOVE_UP, CARET_DOWN as COLLAPSE, CARET_RIGHT as EXPAND,
    CHECK, CIRCLE_DASHED as UNREAD, CIRCLE_NOTCH as SENDING, CLOCK as STALE,
    DOTS_SIX_VERTICAL as DRAG, GEAR, INFO, LOCK_SIMPLE as LOCKED, LOCK_SIMPLE_OPEN as UNLOCKED,
    MAGNIFYING_GLASS as SEARCH, QUESTION, TRASH as REMOVE, WARNING, X as CLOSE,
    X_CIRCLE as REFUSED,
};

/// The arrow of a jog direction.
pub fn arrow(direction: Direction) -> &'static str {
    match direction {
        Direction::Up => regular::ARROW_UP,
        Direction::Down => regular::ARROW_DOWN,
        Direction::Left => regular::ARROW_LEFT,
        Direction::Right => regular::ARROW_RIGHT,
        Direction::UpLeft => regular::ARROW_UP_LEFT,
        Direction::UpRight => regular::ARROW_UP_RIGHT,
        Direction::DownLeft => regular::ARROW_DOWN_LEFT,
        Direction::DownRight => regular::ARROW_DOWN_RIGHT,
    }
}
