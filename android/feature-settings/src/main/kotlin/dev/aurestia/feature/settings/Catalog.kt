package dev.aurestia.feature.settings

internal enum class Section(val title: Int) {
    Sources(R.string.pref_sources), Playback(R.string.pref_playback), Sound(R.string.pref_sound),
    Lyrics(R.string.pref_lyrics), Appearance(R.string.pref_appearance), Home(R.string.pref_home),
    Scrobbling(R.string.pref_scrobbles), Plugins(R.string.pref_plugins), Storage(R.string.pref_downloads),
    Privacy(R.string.pref_privacy), Connect(R.string.pref_connect), Gestures(R.string.pref_gestures),
    About(R.string.pref_about)
}

internal data class Preference(
    val key: String,
    val title: Int,
    val default: Any?,
    val help: Int? = null,
)

internal val sections = mapOf(
    Section.Playback to listOf(
        Preference("playback.quality.wifi", R.string.pref_wifi, "original"),
        Preference("playback.quality.metered", R.string.pref_metered, "kbps192"),
        Preference("playback.autoplay", R.string.pref_autoplay, true),
        Preference("playback.seek_step", R.string.pref_seek, 5),
        Preference("shuffle.rules", R.string.pref_shuffle, null),
        Preference("library.analysis", R.string.pref_analysis, false),
    ),
    Section.Lyrics to listOf(
        Preference("lyrics.layers", R.string.pref_layers, null),
        Preference("lyrics.translate_always", R.string.pref_always, false),
        Preference("lyrics.translate_to", R.string.pref_to, "en"),
    ),
    Section.Appearance to listOf(
        Preference("theme.mode", R.string.pref_mode, "system"),
        Preference("theme.accent", R.string.pref_accent, "auto"),
        Preference("ui.appearance.colorStyle", R.string.pref_color_style, "vibrant"),
        Preference("ui.visualizer.gradient", R.string.pref_gradient, true),
        Preference("theme.contrast", R.string.pref_contrast, 0),
        Preference("theme.reduce_motion", R.string.pref_motion, null),
        Preference("app.language", R.string.pref_language, ""),
    ),
    Section.Home to listOf(Preference("home.show_on_start", R.string.pref_start, true)),
    Section.Plugins to listOf(
        Preference("plugins.auto_update", R.string.plugin_auto_update, false, R.string.plugin_auto_update_help),
        Preference("library.keep_when_off", R.string.pref_keep, true),
    ),
    Section.Storage to listOf(
        Preference("downloads.quality", R.string.pref_quality, "original"),
        Preference("downloads.metered", R.string.pref_mobile, false),
        Preference("cache.limit_bytes", R.string.pref_cache, 1024L * 1024 * 1024),
    ),
    Section.Privacy to listOf(
        Preference("privacy.offline_only", R.string.pref_offline, false, R.string.pref_offline_help),
        Preference("lyrics.online", R.string.pref_online, true, R.string.pref_online_help),
        Preference("covers.online", R.string.pref_covers, true, R.string.pref_covers_help),
        Preference("scrobble.listenbrainz", R.string.pref_lb, false, R.string.pref_history_help),
        Preference("scrobble.lastfm", R.string.pref_lfm, false, R.string.pref_history_help),
        Preference("scrobble.server_status", R.string.pref_server_status, false, R.string.pref_server_status_help),
        Preference("art.zerochan_user", R.string.pref_zerochan, "", R.string.pref_zerochan_help),
        Preference("lyrics.translate_service", R.string.pref_service, null, R.string.pref_service_help),
        Preference("connect.relay", R.string.pref_relay, "", R.string.pref_relay_help),
        Preference("connect.device_name", R.string.pref_device, ""),
    ),
    Section.Gestures to listOf(
        Preference("ui.swipeQueue", R.string.pref_queue, true),
        Preference("ui.swipeLike", R.string.pref_like, true),
    ),
)

internal val composites = mapOf(
    "lyrics.layers" to listOf(
        Preference("reading", R.string.pref_reading, true),
        Preference("romanized", R.string.pref_romanized, false),
        Preference("translation", R.string.pref_translation, false),
    ),
    "shuffle.rules" to listOf(
        Preference("artistGap", R.string.pref_artist_gap, 3),
        Preference("albumGap", R.string.pref_album_gap, 1),
        Preference("recencyWeight", R.string.pref_weight, 0.5),
        Preference("skipUnderS", R.string.pref_short, 0),
        Preference("skipRatingAtMost", R.string.pref_rating, 0),
    ),
)
