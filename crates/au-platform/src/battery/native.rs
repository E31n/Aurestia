//! The real battery through `starship-battery`.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Battery;
use starship_battery::units::ratio::percent;
use starship_battery::{Manager, State};

use super::System;

pub(super) struct Native;

impl System for Native {
    fn read(&self) -> Result<Option<Battery>, CoreError> {
        let manager = Manager::new().map_err(failure)?;
        let batteries = manager.batteries().map_err(failure)?;
        let Some(battery) = batteries.flatten().next() else {
            return Ok(None);
        };
        let level = battery.state_of_charge().get::<percent>();
        let level = level.clamp(0.0, 100.0).round() as u8;
        let charging = matches!(battery.state(), State::Charging | State::Full | State::Paused);
        Ok(Some(Battery {
            percent: level,
            charging,
        }))
    }
}

fn failure(error: starship_battery::Error) -> CoreError {
    CoreError::new(ErrorCode::Internal, format!("cannot read the battery: {error}"))
}
