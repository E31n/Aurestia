# Stereo mixing

The speaker gains and peak normalization in `downmix.rs` follow the safe mix
in sympHH, `src/channels.rs`, commit
`f56808cbf49255deb2e1064940ed397540a740bd` (GPL-3.0-only).
Aurestia builds its matrix from Symphonia speaker positions and explicit
channel labels. It does not infer a speaker assignment from the channel count.

The [AAC decoder notice](../../../../vendor/symphonia-codec-aac/NOTICE.md)
documents the MPL-2.0 source and modifications separately.
