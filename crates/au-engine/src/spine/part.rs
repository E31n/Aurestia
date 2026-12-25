//! The modules by name, and the tasks that carry out what they are asked for.

/// An enum whose items know their names and their order.
macro_rules! named {
    ($(#[$meta:meta])* $type:ident { $($(#[$note:meta])* $item:ident $name:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $type {
            $($(#[$note])* $item,)+
        }

        impl $type {
            pub const ALL: &[Self] = &[$(Self::$item),+];

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$item => $name,)+
                }
            }
        }
    };
}

named! {
    /// A module. They start in this order and stop in the opposite one. Whoever only listens comes before whoever makes
    /// news: when the app closes, the player goes first, and the others still write down what it leaves behind.
    Part {
        /// Belongs to the spine: network, battery and warnings.
        System "system",
        Settings "settings",
        Library "library",
        Query "query",
        Canvas "canvas",
        Policy "policy",
        Automix "automix",
        Discovery "discovery",
        Playlists "playlists",
        Downloads "downloads",
        Scrobble "scrobble",
        Lyrics "lyrics",
        Theme "theme",
        Covers "covers",
        Sound "sound",
        Session "session",
        Sources "sources",
        Queues "queues",
        Queue "queue",
        Playback "playback",
        Practice "practice",
        Connect "connect",
        Together "together",
        Widgets "widgets",
        Home "home",
    }
}

named! {
    /// One task with a queue of its own. It carries out its intents in order, and no other domain waits for it.
    Domain {
        /// Playback and queue change together.
        Player "player",
        Library "library intents",
        Playlists "playlist intents",
        Sources "source intents",
        Lyrics "lyrics intents",
        Theme "theme intents",
        Home "home intents",
        Widgets "widget intents",
        Downloads "download intents",
        Settings "settings intents",
        Sound "sound intents",
        Connect "connect intents",
    }
}
