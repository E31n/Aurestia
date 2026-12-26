package dev.aurestia.design

import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource

@Composable
fun AppIcon(name: String, description: String? = null, modifier: Modifier = Modifier, tint: Color = LocalContentColor.current) {
    Icon(painterResource(iconResource(name)), description, modifier, tint)
}

// Solar Bold by 480 Design, converted from the kit. See assets/Solar-LICENSE.md.
private fun iconResource(name: String) = when (name) {
    "aurestia-star" -> R.drawable.au_aurestia_star
    "play" -> R.drawable.au_play
    "pause" -> R.drawable.au_pause
    "stop" -> R.drawable.au_stop
    "skip-previous" -> R.drawable.au_skip_previous
    "skip-next" -> R.drawable.au_skip_next
    "shuffle" -> R.drawable.au_shuffle
    "repeat" -> R.drawable.au_repeat
    "repeat-one" -> R.drawable.au_repeat_one
    "heart" -> R.drawable.au_heart
    "playlist" -> R.drawable.au_playlist
    "playlist-2" -> R.drawable.au_playlist_2
    "list-arrow-up" -> R.drawable.au_list_arrow_up
    "list-arrow-down" -> R.drawable.au_list_arrow_down
    "list-plus" -> R.drawable.au_list_plus
    "chat-square-quote" -> R.drawable.au_chat_square_quote
    "search" -> R.drawable.au_search
    "music-note" -> R.drawable.au_music_note
    "vinyl" -> R.drawable.au_vinyl
    "user-speak-rounded" -> R.drawable.au_user_speak_rounded
    "users-group-rounded" -> R.drawable.au_users_group_rounded
    "music-library-2" -> R.drawable.au_music_library_2
    "folder" -> R.drawable.au_folder
    "home-smile" -> R.drawable.au_home_smile
    "widget-5" -> R.drawable.au_widget_5
    "stars-minimalistic" -> R.drawable.au_stars_minimalistic
    "cloud-download" -> R.drawable.au_cloud_download
    "check-circle" -> R.drawable.au_check_circle
    "server" -> R.drawable.au_server
    "monitor" -> R.drawable.au_monitor
    "speaker" -> R.drawable.au_speaker
    "headphones-round" -> R.drawable.au_headphones_round
    "screencast" -> R.drawable.au_screencast
    "volume-loud" -> R.drawable.au_volume_loud
    "volume-small" -> R.drawable.au_volume_small
    "volume-cross" -> R.drawable.au_volume_cross
    "tuning-3" -> R.drawable.au_tuning_3
    "soundwave" -> R.drawable.au_soundwave
    "chart-2" -> R.drawable.au_chart_2
    "history" -> R.drawable.au_history
    "settings" -> R.drawable.au_settings
    "pen" -> R.drawable.au_pen
    "menu-dots" -> R.drawable.au_menu_dots
    "add" -> R.drawable.au_add
    "minus" -> R.drawable.au_minus
    "close" -> R.drawable.au_close
    "check" -> R.drawable.au_check
    "trash-bin-trash" -> R.drawable.au_trash_bin_trash
    "copy" -> R.drawable.au_copy
    "share" -> R.drawable.au_share
    "link" -> R.drawable.au_link
    "arrow-left" -> R.drawable.au_arrow_left
    "alt-arrow-right" -> R.drawable.au_alt_arrow_right
    "alt-arrow-down" -> R.drawable.au_alt_arrow_down
    "info-circle" -> R.drawable.au_info_circle
    "danger-triangle" -> R.drawable.au_danger_triangle
    "danger-circle" -> R.drawable.au_danger_circle
    "alarm-sleep" -> R.drawable.au_alarm_sleep
    "bookmark" -> R.drawable.au_bookmark
    "star" -> R.drawable.au_star
    "hamburger-menu" -> R.drawable.au_hamburger_menu
    "sort-by-time" -> R.drawable.au_sort_by_time
    "user" -> R.drawable.au_user
    "download" -> R.drawable.au_download
    "archive" -> R.drawable.au_archive
    "book" -> R.drawable.au_book
    "square-academic-cap" -> R.drawable.au_square_academic_cap
    "refresh" -> R.drawable.au_refresh
    "restart" -> R.drawable.au_restart
    "lock" -> R.drawable.au_lock
    "cloud" -> R.drawable.au_cloud
    "list" -> R.drawable.au_list
    "camera" -> R.drawable.au_camera
    "microphone-2" -> R.drawable.au_microphone_2
    "globe" -> R.drawable.au_globe
    "diskette" -> R.drawable.au_diskette
    "moon" -> R.drawable.au_moon
    "sun" -> R.drawable.au_sun
    "bell" -> R.drawable.au_bell
    "filters" -> R.drawable.au_filters
    "eye" -> R.drawable.au_eye
    "eye-closed" -> R.drawable.au_eye_closed
    "arrow-up" -> R.drawable.au_arrow_up
    "arrow-down" -> R.drawable.au_arrow_down
    "music-notes" -> R.drawable.au_music_notes
    "music-note-2" -> R.drawable.au_music_note_2
    "record" -> R.drawable.au_record
    "circle-bottom-up" -> R.drawable.au_circle_bottom_up
    else -> R.drawable.au_music_note
}
