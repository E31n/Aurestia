//! Finding everything wrong with the blocks, versions and data of a manifest, all at once.

use au_contracts::json::Problem;
use au_contracts::theme::Rgba;
use serde_json::{Map, Value};

use super::expr::{Condition, Template};
use crate::frame::Limits;

pub(crate) const KNOWN_ACTIONS: &[&str] = &[
    "playback.toggle",
    "playback.play",
    "playback.pause",
    "playback.next",
    "playback.previous",
    "playback.stop",
    "playback.seek",
    "playback.volume",
    "playback.speed",
    "playback.pitch",
    "queue.play",
    "queue.playNext",
    "queue.add",
    "queue.jump",
    "queue.switch",
    "queue.shuffle",
    "queue.repeat",
    "track.like",
    "track.rate",
    "track.bookmark",
    "playlist.add",
    "downloads.add",
    "sources.rescan",
    "sound.eq",
    "sound.output",
    "sound.ambient",
    "sound.sleep",
    "sound.crossfade",
    "lyrics.translate",
    "lyrics.layer",
    "home.preset",
    "home.hideTiles",
    "theme.mode",
    "app.open",
    "app.command",
    "web.open",
];

const DATA_FROM: &[&str] = &[
    "tracks",
    "albums",
    "artists",
    "playlists",
    "recent",
    "mixes",
    "bookmarks",
    "search",
];
const DATA_SORT: &[&str] = &[
    "title",
    "artist",
    "album",
    "added",
    "lastPlayed",
    "playCount",
    "duration",
    "rating",
    "year",
    "random",
];
const DATA_FILTERS: &[&str] = &[
    "playlist", "album", "artist", "genre", "source", "liked", "text", "rules",
];

const BLOCK_KINDS: &[&str] = &[
    "column", "row", "stack", "grid", "scroll", "carousel", "each", "text", "cover", "picture", "icon", "emblem",
    "bar", "ring", "chart", "stars", "spectrum", "lyric", "button", "slider", "toggle", "space",
];
const COMMON_FIELDS: &[&str] = &[
    "kind", "if", "press", "hold", "grow", "w", "h", "dx", "dy", "turn", "lift", "pad", "fill", "round", "opacity",
    "enter", "key", "pulse", "label",
];

pub(crate) fn check(manifest: &Value) -> Vec<Problem> {
    let mut checker = Checker {
        problems: Vec::new(),
        limits: Limits::default(),
        count: 0,
    };
    let Some(fields) = manifest.as_object() else {
        checker.problem("", "a widget manifest must be a JSON object");
        return checker.problems;
    };
    if let Some(view) = fields.get("view") {
        checker.count = 0;
        checker.block(view, "view", 1);
    }
    if let Some(views) = fields.get("views") {
        match views.as_array() {
            None => checker.problem("views", "views must be a list of versions"),
            Some(versions) => {
                if versions.len() > 16 {
                    checker.problem("views", "there are at most 16 versions of a view");
                }
                for (index, version) in versions.iter().take(16).enumerate() {
                    let base = format!("views[{index}]");
                    let Some(version_fields) = version.as_object() else {
                        checker.problem(&base, "a version must be an object with a view");
                        continue;
                    };
                    let valid_from = version_fields.get("from").is_none_or(|from| {
                        from.as_array().filter(|pair| pair.len() == 2).is_some_and(|pair| {
                            pair.iter()
                                .all(|v| v.as_f64().is_some_and(|n| n.is_finite() && (0.0..1.0e6).contains(&n)))
                        })
                    });
                    if !valid_from {
                        checker.problem(
                            &format!("{base}.from"),
                            "from must be two numbers, [width, height], that are not negative",
                        );
                    }
                    match version_fields.get("view") {
                        Some(view) => {
                            checker.count = 0;
                            checker.block(view, &format!("{base}.view"), 1);
                        }
                        None => checker.problem(&format!("{base}.view"), "a version needs a view"),
                    }
                    for key in version_fields.keys() {
                        if key != "from" && key != "view" {
                            checker.problem(
                                &format!("{base}.{key}"),
                                format!("unknown field \"{key}\" in a version"),
                            );
                        }
                    }
                }
            }
        }
    }
    if let Some(data) = fields.get("data") {
        checker.data(data);
    }
    checker.problems
}

struct Checker {
    problems: Vec<Problem>,
    limits: Limits,
    count: usize,
}

impl Checker {
    fn problem(&mut self, path: &str, message: impl Into<String>) {
        self.problems.push(Problem {
            path: path.to_string(),
            message: message.into(),
        });
    }

    fn at(&self, base: &str, key: &str) -> String {
        if base.is_empty() {
            key.to_string()
        } else {
            format!("{base}.{key}")
        }
    }

    fn block(&mut self, value: &Value, path: &str, depth: usize) {
        if depth > self.limits.max_depth {
            self.problem(
                path,
                format!("blocks cannot be nested deeper than {} levels", self.limits.max_depth),
            );
            return;
        }
        if self.count >= self.limits.max_blocks {
            self.problem(path, format!("a frame holds at most {} blocks", self.limits.max_blocks));
            return;
        }
        self.count += 1;
        let Some(fields) = value.as_object() else {
            self.problem(path, "a block must be a JSON object");
            return;
        };
        let kind = match fields.get("kind") {
            Some(Value::String(kind)) if BLOCK_KINDS.contains(&kind.as_str()) => kind.as_str(),
            Some(Value::String(kind)) => {
                self.problem(&self.at(path, "kind"), format!("unknown block \"{kind}\""));
                return;
            }
            Some(_) => {
                self.problem(&self.at(path, "kind"), "kind must be the name of a block");
                return;
            }
            None => {
                self.problem(&self.at(path, "kind"), "every block needs a kind");
                return;
            }
        };
        self.common(fields, path);
        match kind {
            "column" | "row" => {
                self.maybe_number(fields, path, "gap", 0.0);
                self.enum_field(fields, path, "align", &["start", "center", "end", "stretch"]);
                self.enum_field(fields, path, "justify", &["start", "center", "end", "between"]);
                self.children(fields, path, depth);
                self.known_fields(fields, path, &["gap", "align", "justify", "children"]);
            }
            "stack" | "scroll" => {
                self.children(fields, path, depth);
                self.known_fields(fields, path, &["children"]);
            }
            "grid" => {
                self.integer_field(fields, path, "columns", 1, 16);
                self.maybe_number(fields, path, "gap", 0.0);
                self.children(fields, path, depth);
                self.known_fields(fields, path, &["columns", "gap", "children"]);
            }
            "carousel" => {
                self.positive_number(fields, path, "every", 0.0);
                self.children(fields, path, depth);
                self.known_fields(fields, path, &["every", "children"]);
            }
            "each" => {
                match fields.get("in") {
                    Some(Value::String(text)) => match Template::parse(text) {
                        Err(message) => self.problem(&self.at(path, "in"), message),
                        Ok(template) => {
                            if template.lone().is_none_or(|slot| !slot.filters.is_empty()) {
                                self.problem(&self.at(path, "in"), "in must be one value path such as {songs}");
                            }
                        }
                    },
                    Some(_) => self.problem(&self.at(path, "in"), "in must be a value path"),
                    None => self.problem(&self.at(path, "in"), "each needs 'in': the list to repeat"),
                }
                if let Some(max) = fields.get("max")
                    && !max.as_f64().is_some_and(|n| n.is_finite() && (1.0..=50.0).contains(&n))
                {
                    self.problem(&self.at(path, "max"), "max must be a whole number from 1 to 50");
                }
                match fields.get("show") {
                    Some(show) => self.block(show, &self.at(path, "show"), depth + 1),
                    None => self.problem(&self.at(path, "show"), "each needs a 'show' block"),
                }
                if let Some(empty) = fields.get("empty") {
                    self.block(empty, &self.at(path, "empty"), depth + 1);
                }
                self.known_fields(fields, path, &["in", "max", "show", "empty"]);
            }
            "text" => {
                self.template(fields, path, "value");
                self.enum_field(
                    fields,
                    path,
                    "role",
                    &["display", "title", "body", "label", "mono", "numeral"],
                );
                self.color_field(fields, path, "color");
                self.enum_field(fields, path, "align", &["start", "center", "end"]);
                if let Some(lines) = fields.get("lines")
                    && !lines
                        .as_f64()
                        .is_some_and(|n| n.is_finite() && (0.0..=255.0).contains(&n))
                {
                    self.problem(&self.at(path, "lines"), "lines must be a whole number from 0 to 255");
                }
                self.positive_number(fields, path, "scale", 0.0);
                self.known_fields(fields, path, &["value", "role", "color", "align", "lines", "scale"]);
            }
            "cover" => {
                self.template(fields, path, "of");
                self.positive_number(fields, path, "size", 0.0);
                self.known_fields(fields, path, &["of", "size"]);
            }
            "picture" => {
                self.template(fields, path, "art");
                self.enum_field(fields, path, "fit", &["cover", "contain"]);
                self.known_fields(fields, path, &["art", "fit"]);
            }
            "icon" => {
                self.template(fields, path, "name");
                self.positive_number(fields, path, "size", 0.0);
                self.color_field(fields, path, "color");
                self.known_fields(fields, path, &["name", "size", "color"]);
            }
            "emblem" => {
                self.positive_number(fields, path, "size", 0.0);
                self.known_fields(fields, path, &["size"]);
            }
            "bar" | "ring" => {
                self.unit_value(fields, path, "value");
                self.color_field(fields, path, "color");
                self.color_field(fields, path, "track");
                if kind == "ring" {
                    self.positive_number(fields, path, "size", 0.0);
                    self.positive_number(fields, path, "width", 0.0);
                    self.children(fields, path, depth);
                    self.known_fields(fields, path, &["value", "color", "track", "size", "width", "children"]);
                } else {
                    self.known_fields(fields, path, &["value", "color", "track"]);
                }
            }
            "chart" => {
                match fields.get("values") {
                    Some(Value::Array(list)) => {
                        if list.len() > self.limits.max_list {
                            self.problem(
                                &self.at(path, "values"),
                                format!("a chart shows at most {} values", self.limits.max_list),
                            );
                        }
                        for (i, entry) in list.iter().enumerate() {
                            if !entry.as_f64().is_some_and(f64::is_finite) {
                                self.problem(
                                    &format!("{}.values[{i}]", path),
                                    "a chart value must be a finite number",
                                );
                            }
                        }
                    }
                    Some(Value::String(_)) => self.template(fields, path, "values"),
                    Some(_) => self.problem(
                        &self.at(path, "values"),
                        "values must be a list of numbers or a value path",
                    ),
                    None => {}
                }
                self.enum_field(fields, path, "style", &["bars", "line", "heat"]);
                self.color_field(fields, path, "color");
                self.known_fields(fields, path, &["values", "style", "color"]);
            }
            "stars" => {
                match fields.get("value") {
                    Some(Value::Number(number)) => {
                        let ok = number
                            .as_f64()
                            .is_some_and(|n| n.is_finite() && (0.0..=5.0).contains(&n));
                        if !ok {
                            self.problem(&self.at(path, "value"), "a rating is a number from 0 to 5");
                        }
                    }
                    Some(Value::String(_)) => self.template(fields, path, "value"),
                    Some(_) => self.problem(&self.at(path, "value"), "a rating is a number or a value path"),
                    None => {}
                }
                self.template(fields, path, "track");
                self.known_fields(fields, path, &["value", "track"]);
            }
            "spectrum" => {
                self.template(fields, path, "style");
                if fields.get("bars").is_some_and(Value::is_string) {
                    self.template(fields, path, "bars");
                } else {
                    self.integer_field(fields, path, "bars", 1, 255);
                }
                self.color_field(fields, path, "color");
                self.spectrum_look(fields, path);
                self.known_fields(fields, path, &["style", "bars", "color", "look"]);
            }
            "lyric" => {
                self.integer_field(fields, path, "lines", 1, 5);
                if let Some(translation) = fields.get("translation")
                    && !translation.is_boolean()
                {
                    self.problem(&self.at(path, "translation"), "translation must be true or false");
                }
                self.color_field(fields, path, "color");
                self.known_fields(fields, path, &["lines", "translation", "color"]);
            }
            "button" => {
                self.template(fields, path, "icon");
                self.template(fields, path, "text");
                self.enum_field(fields, path, "look", &["filled", "soft", "plain"]);
                self.known_fields(fields, path, &["icon", "text", "look"]);
            }
            "slider" => {
                self.bind_field(fields, path, &["volume", "position", "speed", "pitch", "crossfade"]);
                self.color_field(fields, path, "color");
                self.known_fields(fields, path, &["of", "color"]);
            }
            "toggle" => {
                self.bind_field(fields, path, &["shuffle", "repeat", "liked", "muted", "eq", "autoplay"]);
                self.template(fields, path, "icon");
                self.color_field(fields, path, "color");
                self.known_fields(fields, path, &["of", "icon", "color"]);
            }
            "space" => self.known_fields(fields, path, &[]),
            _ => {}
        }
    }

    fn common(&mut self, fields: &Map<String, Value>, path: &str) {
        if let Some(condition) = fields.get("if")
            && let Err(message) = match condition.as_str() {
                Some(text) => Condition::parse(text).map(|_| ()),
                None => Err("if must be a condition string".into()),
            }
        {
            self.problem(&self.at(path, "if"), message);
        }
        for key in ["press", "hold"] {
            if let Some(action) = fields.get(key) {
                self.action(action, &self.at(path, key));
            }
        }
        if let Some(grow) = fields.get("grow")
            && !grow.as_f64().is_some_and(|n| n.is_finite() && n >= 0.0)
        {
            self.problem(&self.at(path, "grow"), "grow must be a number that is not negative");
        }
        for key in ["w", "h"] {
            if self.filled_in(fields, path, key) {
                continue;
            }
            if let Some(size) = fields.get(key)
                && !size.as_f64().is_some_and(|n| n.is_finite() && n > 0.0)
            {
                self.problem(&self.at(path, key), format!("{key} must be a positive number of units"));
            }
        }
        for key in ["dx", "dy", "turn"] {
            if !self.filled_in(fields, path, key) {
                self.maybe_number(fields, path, key, 0.0);
            }
        }
        if fields.contains_key("turn")
            && fields
                .get("kind")
                .and_then(Value::as_str)
                .is_some_and(|kind| !matches!(kind, "cover" | "picture" | "icon"))
        {
            self.problem(
                &self.at(path, "turn"),
                "only a cover, a picture or an icon can be turned",
            );
        }
        self.maybe_number(fields, path, "lift", 0.0);
        self.maybe_number(fields, path, "pad", 0.0);
        self.color_field(fields, path, "fill");
        for key in ["round", "pulse"] {
            let ok = fields.get(key).is_none_or(|value| {
                value
                    .as_f64()
                    .is_some_and(|n| n.is_finite() && n >= 0.0 && (key == "round" || n <= 1.0))
            });
            if !ok {
                let message = if key == "pulse" {
                    "pulse must be a number from 0 to 1"
                } else {
                    "round must be a number that is not negative"
                };
                self.problem(&self.at(path, key), message);
            }
        }
        if !self.filled_in(fields, path, "opacity")
            && let Some(opacity) = fields.get("opacity")
            && !opacity
                .as_f64()
                .is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
        {
            self.problem(&self.at(path, "opacity"), "opacity must be a number from 0 to 1");
        }
        self.enum_field(fields, path, "enter", &["none", "fade", "slide", "type"]);
        self.template(fields, path, "key");
        self.template(fields, path, "label");
    }

    fn children(&mut self, fields: &Map<String, Value>, path: &str, depth: usize) {
        let Some(children) = fields.get("children") else {
            return;
        };
        let Some(list) = children.as_array() else {
            self.problem(&self.at(path, "children"), "children must be a list of blocks");
            return;
        };
        if list.len() > self.limits.max_blocks {
            self.problem(
                &self.at(path, "children"),
                format!("a frame holds at most {} blocks", self.limits.max_blocks),
            );
        }
        for (index, child) in list.iter().enumerate() {
            if self.count >= self.limits.max_blocks {
                break;
            }
            self.block(child, &format!("{}.children[{index}]", path), depth + 1);
        }
    }

    fn action(&mut self, value: &Value, path: &str) {
        match value {
            Value::String(name) => {
                if !KNOWN_ACTIONS.contains(&name.as_str()) {
                    self.problem(path, format!("unknown action \"{name}\""));
                }
            }
            Value::Object(fields) => {
                for key in fields.keys() {
                    if key != "name" && key != "args" && key != "grants" {
                        self.problem(
                            &format!("{path}.{key}"),
                            format!("unknown field \"{key}\" in an action"),
                        );
                    }
                }
                match fields.get("name") {
                    Some(Value::String(name)) if KNOWN_ACTIONS.contains(&name.as_str()) => {}
                    Some(Value::String(name)) => {
                        self.problem(&format!("{path}.name"), format!("unknown action \"{name}\""));
                    }
                    Some(_) => self.problem(&format!("{path}.name"), "an action name must be text"),
                    None => self.problem(&format!("{path}.name"), "an action needs a name"),
                }
                if let Some(args) = fields.get("args") {
                    match args {
                        Value::Object(args) => {
                            for (key, arg) in args {
                                self.template_value(arg, &format!("{path}.args.{key}"));
                            }
                        }
                        _ => self.problem(&format!("{path}.args"), "action arguments must be an object"),
                    }
                }
            }
            _ => self.problem(path, "an action is its name, or an object with name and args"),
        }
    }

    fn template_value(&mut self, value: &Value, path: &str) {
        self.template_value_at(value, path, 0);
    }

    fn template_value_at(&mut self, value: &Value, path: &str, depth: usize) {
        if depth > 32 {
            self.problem(path, "values cannot be nested deeper than 32 levels");
            return;
        }
        match value {
            Value::String(text) => match Template::parse(text) {
                Err(message) => self.problem(path, message),
                Ok(template) => {
                    let lone_live = template
                        .lone()
                        .is_some_and(|slot| slot.filters.is_empty() && slot.path.live().is_some());
                    for slot in template.slots() {
                        if !slot.path.as_str().starts_with("live.") {
                            continue;
                        }
                        if slot.path.live().is_none() {
                            self.problem(path, format!("unknown live value \"{}\"", slot.path.as_str()));
                        } else if !lone_live {
                            self.problem(path, "a live value must stand alone");
                        }
                    }
                }
            },
            Value::Array(list) => {
                for (index, entry) in list.iter().take(300).enumerate() {
                    self.template_value_at(entry, &format!("{path}[{index}]"), depth + 1);
                }
            }
            Value::Object(fields) => {
                for (key, entry) in fields.iter().take(300) {
                    self.template_value_at(entry, &format!("{path}.{key}"), depth + 1);
                }
            }
            _ => {}
        }
    }

    fn data(&mut self, value: &Value) {
        let Some(lists) = value.as_object() else {
            self.problem("data", "data must be an object with the lists of the widget");
            return;
        };
        if lists.len() > 32 {
            self.problem("data", "a widget asks for at most 32 data lists");
        }
        for (name, spec) in lists.iter().take(32) {
            let base = format!("data.{name}");
            if name.is_empty() {
                self.problem(&base, "a data list needs a name");
            }
            let Some(fields) = spec.as_object() else {
                self.problem(&base, "a data list must be an object");
                continue;
            };
            match fields.get("from") {
                Some(Value::String(from)) if DATA_FROM.contains(&from.as_str()) => {}
                Some(Value::String(from)) => {
                    self.problem(&format!("{base}.from"), format!("unknown data source \"{from}\""));
                }
                Some(_) => self.problem(&format!("{base}.from"), "from must be the name of a data source"),
                None => self.problem(&format!("{base}.from"), "a data list needs a source in 'from'"),
            }
            for (key, entry) in fields {
                let field = format!("{base}.{key}");
                match key.as_str() {
                    "from" => {}
                    "sort" => {
                        if !entry.as_str().is_some_and(|sort| DATA_SORT.contains(&sort)) {
                            self.problem(&field, "sort must be one of the names of a sort order");
                        }
                    }
                    "pick" => {
                        if entry.as_str() != Some("daily") {
                            self.problem(&field, "pick can only be \"daily\"");
                        }
                    }
                    "limit" => match entry {
                        Value::Number(number) => {
                            let ok = number
                                .as_f64()
                                .is_some_and(|n| n.is_finite() && n.fract() == 0.0 && (1.0..=50.0).contains(&n));
                            if !ok {
                                self.problem(&field, "limit must be a whole number from 1 to 50");
                            }
                        }
                        Value::String(_) => self.template(fields, &base, "limit"),
                        _ => self.problem(&field, "limit must be a number from 1 to 50 or a value path"),
                    },
                    key if DATA_FILTERS.contains(&key) => {
                        if key == "text" && !matches!(entry, Value::String(_)) {
                            self.problem(&field, "text must be text");
                        } else {
                            self.template_value(entry, &field);
                        }
                    }
                    other => {
                        self.problem(&field, format!("unknown field \"{other}\" in a data list"));
                    }
                }
            }
        }
    }

    /// A number may also be a text with braces, which the data fills in.
    fn filled_in(&mut self, fields: &Map<String, Value>, path: &str, key: &str) -> bool {
        let from_data = fields
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|text| text.contains('{'));
        if from_data {
            self.template(fields, path, key);
        }
        from_data
    }

    fn template(&mut self, fields: &Map<String, Value>, path: &str, key: &str) {
        let Some(value) = fields.get(key) else {
            return;
        };
        self.template_value(value, &self.at(path, key));
    }

    fn spectrum_look(&mut self, fields: &Map<String, Value>, path: &str) {
        let at = self.at(path, "look");
        let look = match fields.get("look") {
            Some(Value::Object(look)) => look,
            Some(_) => return self.problem(&at, "look is an object"),
            None => return,
        };
        let numbers = [("thickness", 10, 200), ("length", 20, 150), ("rounding", 0, 100)];
        for (key, low, high) in numbers.into_iter().chain([("tipSize", 50, 400), ("hole", 40, 160)]) {
            if look.get(key).is_some_and(Value::is_string) {
                self.template(look, &at, key);
            } else {
                self.integer_field(look, &at, key, low, high);
            }
        }
        for key in ["segments", "tips", "echo", "flip", "centred", "fade"] {
            match look.get(key) {
                Some(Value::String(_)) => self.template(look, &at, key),
                Some(Value::Bool(_)) | None => {}
                Some(_) => self.problem(&self.at(&at, key), format!("{key} must be true or false")),
            }
        }
        let known = [
            "thickness",
            "length",
            "rounding",
            "tipSize",
            "hole",
            "segments",
            "tips",
            "echo",
            "flip",
            "centred",
            "fade",
        ];
        for key in look.keys().filter(|key| !known.contains(&key.as_str())) {
            self.problem(&self.at(&at, key), "a visualiser has no such option");
        }
    }

    fn color_field(&mut self, fields: &Map<String, Value>, path: &str, key: &str) {
        let Some(value) = fields.get(key) else {
            return;
        };
        let valid = match value.as_str() {
            Some(text) if text.starts_with('#') => text.parse::<Rgba>().is_ok(),
            Some(text) => !text.is_empty() && !text.chars().any(char::is_whitespace),
            None => false,
        };
        if !valid {
            self.problem(
                &self.at(path, key),
                "a colour is a theme token name or #RRGGBB / #RRGGBBAA",
            );
        }
    }

    fn enum_field(&mut self, fields: &Map<String, Value>, path: &str, key: &str, allowed: &[&str]) {
        let Some(value) = fields.get(key) else {
            return;
        };
        if !value.as_str().is_some_and(|name| allowed.contains(&name)) {
            self.problem(
                &self.at(path, key),
                format!("{key} must be one of: {}", allowed.join(", ")),
            );
        }
    }

    fn maybe_number(&mut self, fields: &Map<String, Value>, path: &str, key: &str, _default: f64) {
        if let Some(value) = fields.get(key)
            && !value.as_f64().is_some_and(f64::is_finite)
        {
            self.problem(&self.at(path, key), format!("{key} must be a number"));
        }
    }

    fn positive_number(&mut self, fields: &Map<String, Value>, path: &str, key: &str, _default: f64) {
        if let Some(value) = fields.get(key)
            && !value.as_f64().is_some_and(|n| n.is_finite() && n > 0.0)
        {
            self.problem(&self.at(path, key), format!("{key} must be a positive number"));
        }
    }

    fn integer_field(&mut self, fields: &Map<String, Value>, path: &str, key: &str, low: u64, high: u64) {
        if let Some(value) = fields.get(key)
            && !value
                .as_f64()
                .is_some_and(|n| n.is_finite() && n.fract() == 0.0 && (low as f64..=high as f64).contains(&n))
        {
            self.problem(
                &self.at(path, key),
                format!("{key} must be a whole number from {low} to {high}"),
            );
        }
    }

    fn unit_value(&mut self, fields: &Map<String, Value>, path: &str, key: &str) {
        let Some(value) = fields.get(key) else {
            return;
        };
        match value {
            Value::Number(number) => {
                if !number
                    .as_f64()
                    .is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
                {
                    self.problem(&self.at(path, key), "value must be a number from 0 to 1");
                }
            }
            Value::String(_) => self.template(fields, path, key),
            _ => self.problem(
                &self.at(path, key),
                "value must be a number from 0 to 1 or a value path",
            ),
        }
    }

    fn bind_field(&mut self, fields: &Map<String, Value>, path: &str, fixed: &[&str]) {
        let Some(value) = fields.get("of") else {
            self.problem(&self.at(path, "of"), "a control needs to say what it changes in 'of'");
            return;
        };
        let Some(name) = value.as_str() else {
            self.problem(&self.at(path, "of"), "of must be the name of what it changes");
            return;
        };
        let allowed = fixed.contains(&name) || name.strip_prefix("ambient:").is_some_and(|sound| !sound.is_empty());
        if !allowed {
            self.problem(&self.at(path, "of"), format!("unknown control target \"{name}\""));
        }
    }

    fn known_fields(&mut self, fields: &Map<String, Value>, path: &str, block_fields: &[&str]) {
        for key in fields.keys() {
            if !COMMON_FIELDS.contains(&key.as_str()) && !block_fields.contains(&key.as_str()) {
                self.problem(&self.at(path, key), format!("unknown field \"{key}\""));
            }
        }
    }
}
