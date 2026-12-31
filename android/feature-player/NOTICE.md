# sympHH visualizer colours and backdrop

Copyright (c) Ichi-Kawaii. Licensed under [GPL-3.0-only](https://github.com/symphh-rs/symphh-player/blob/efaa08aedb574ea958160dc83150cf071dd6be4a/LICENSE).

`StageBackdrop.kt` and `StageColors.kt` adapt [sympHH](https://github.com/symphh-rs/symphh-player)
commit `efaa08aedb574ea958160dc83150cf071dd6be4a`.

- [src/backdrop.rs](https://github.com/symphh-rs/symphh-player/blob/efaa08aedb574ea958160dc83150cf071dd6be4a/src/backdrop.rs) supplies the thumbnail blur and luminance treatment.
- [src/app.rs](https://github.com/symphh-rs/symphh-player/blob/efaa08aedb574ea958160dc83150cf071dd6be4a/src/app.rs) and [src/material.rs](https://github.com/symphh-rs/symphh-player/blob/efaa08aedb574ea958160dc83150cf071dd6be4a/src/material.rs) inform the backdrop drift and colour choices. Android moves the prepared image and derives HSL palettes from the album cover.
