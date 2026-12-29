package dev.aurestia.aurestia

// Keys mirror the engine's notices.en.ftl files. Use direct IDs so release shrinking keeps the messages.
internal fun noticeString(key: String): Int? = when (key) {
    "spine.not-here-yet" -> R.string.notice_spine_not_here_yet
    "spine.part-failed" -> R.string.notice_spine_part_failed
    "spine.offline" -> R.string.notice_spine_offline
    "spine.timeout" -> R.string.notice_spine_timeout
    "spine.not-found" -> R.string.notice_spine_not_found
    "spine.rate-limited" -> R.string.notice_spine_rate_limited
    "spine.conflict" -> R.string.notice_spine_conflict
    "spine.unauthorized" -> R.string.notice_spine_unauthorized
    "spine.permission-denied" -> R.string.notice_spine_permission_denied
    "spine.invalid-input" -> R.string.notice_spine_invalid_input
    "spine.media-unplayable" -> R.string.notice_spine_media_unplayable
    "spine.device-unavailable" -> R.string.notice_spine_device_unavailable
    "spine.storage-full" -> R.string.notice_spine_storage_full
    "spine.corrupt" -> R.string.notice_spine_corrupt
    "spine.certificate" -> R.string.notice_spine_certificate
    "spine.blocked-by-browser" -> R.string.notice_spine_blocked_by_browser
    "spine.internal" -> R.string.notice_spine_internal
    "home.recovered" -> R.string.notice_home_recovered
    "home.unknown-action" -> R.string.notice_home_unknown_action
    "lyrics.daily-limit" -> R.string.notice_lyrics_daily_limit
    "lyrics.no-translation-needed" -> R.string.notice_lyrics_no_translation_needed
    "playback.skipped" -> R.string.notice_playback_skipped
    "playback.unplayable" -> R.string.notice_playback_unplayable
    "playback.nobody-has" -> R.string.notice_playback_nobody_has
    "playback.gone" -> R.string.notice_playback_gone
    "playback.gave-up" -> R.string.notice_playback_gave_up
    "playback.version-unplayable" -> R.string.notice_playback_version_unplayable
    "playback.cut-off" -> R.string.notice_playback_cut_off
    "playback.output-lost" -> R.string.notice_playback_output_lost
    "playlists.copied" -> R.string.notice_playlists_copied
    "playlists.duplicate" -> R.string.notice_playlists_duplicate
    "playlists.duplicate-action" -> R.string.notice_playlists_duplicate_action
    "playlists.conflict" -> R.string.notice_playlists_conflict
    "playlists.sync-dropped" -> R.string.notice_playlists_sync_dropped
    "queue.changed" -> R.string.notice_queue_changed
    "queue.nothing-to-play" -> R.string.notice_queue_nothing_to_play
    "queue.empty" -> R.string.notice_queue_empty
    "scrobble.login-again" -> R.string.notice_scrobble_login_again
    "scrobble.dropped" -> R.string.notice_scrobble_dropped
    "sound.offer" -> R.string.notice_sound_offer
    "sound.offer-action" -> R.string.notice_sound_offer_action
    "sound.no-index" -> R.string.notice_sound_no_index
    "sound.invalid-line" -> R.string.notice_sound_invalid_line
    "sound.omitted" -> R.string.notice_sound_omitted
    "sound.builtin" -> R.string.notice_sound_builtin
    "sources.credentials-saved" -> R.string.notice_credentials_saved
    "sources.preferences-restored" -> R.string.notice_preferences_restored
    "sources.insecure" -> R.string.notice_sources_insecure
    "widgets.review-replaced" -> R.string.notice_widgets_review_replaced
    else -> null
}
