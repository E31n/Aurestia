//! What may be written down about an intent. Titles, paths and passwords are nobody's business.

use std::fmt::{self, Write};

use au_contracts::engine::Intent;

/// Shows only the names of the variants: `Playback SetVolume`.
pub(super) struct Kind<'a>(pub &'a Intent);

impl fmt::Display for Kind<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `Debug` would go on with `(SetVolume { value: 0.5 })`. The error of `Names` stops it after the second name.
        let _ = write!(Names { to: f, second: false }, "{:?}", self.0);
        Ok(())
    }
}

struct Names<'a, 'b> {
    to: &'a mut fmt::Formatter<'b>,
    second: bool,
}

impl Write for Names<'_, '_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for letter in text.chars() {
            if letter.is_alphanumeric() {
                self.to.write_char(letter)?;
            } else if letter == '(' && !self.second {
                self.second = true;
                self.to.write_char(' ')?;
            } else {
                return Err(fmt::Error);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use au_contracts::engine::{LoginService, LyricsIntent, PlaybackIntent, SettingsIntent};
    use au_contracts::platform::Secret;

    use super::*;

    #[test]
    fn only_names_are_written() {
        let toggle = Intent::Playback(PlaybackIntent::Toggle);
        assert_eq!(Kind(&toggle).to_string(), "Playback Toggle");
        let login = Intent::Settings(SettingsIntent::Login {
            service: LoginService::LastFm,
            secret: Some(Secret::new("hunter2")),
        });
        assert_eq!(Kind(&login).to_string(), "Settings Login");
        let search = Intent::Lyrics(LyricsIntent::Search {
            artist: "Nova Kei".into(),
            title: "夜".into(),
        });
        assert_eq!(Kind(&search).to_string(), "Lyrics Search");
    }
}
