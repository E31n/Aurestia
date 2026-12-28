//! The controls every screen uses. They are those of `gpui-kit`, with our sizes, colours and names for screen readers.
//!
//! Each one takes the text a screen reader says as an argument, so it cannot be forgotten.

mod buttons;
mod choices;
mod dropdown;
mod field;
mod overlays;
mod range_marks;
mod seek_bar;
mod slider;
mod surfaces;

pub use gpui_kit::component::button::ButtonVariants;
pub use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
pub use gpui_kit::component::{Disableable, Selectable, Sizable};

pub use self::buttons::{
    Chip, IconSized, IconToggle, button, chip, clear_playback_cache_button, hover_background, hover_response, icon,
    icon_button, icon_toggle, moving_icon, navigation_button,
};
pub use self::choices::{Segmented, segmented, switch, switch_only};
pub use self::dropdown::{DropdownState, Entry, dropdown, dropdown_state, on_choose};
pub use self::field::{Field, field, field_state};
pub use self::overlays::{menu_choice, menu_item, menu_submenu, popup_menu, sheet, toast, track_menu_item};
pub use self::range_marks::{RangeHandle, RangeMarks, range_marks};
pub use self::seek_bar::{SeekBar, SeekLook, seek_bar, waveform_shape};
pub use self::slider::{Slider, SliderEvent, SliderState, adjust_volume, slider, slider_state};
pub use self::surfaces::{EmptyState, card, empty_state, skeleton};
pub use crate::icons::IconName;
