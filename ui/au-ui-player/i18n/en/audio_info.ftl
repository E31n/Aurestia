# Stages in the order audio passes through the local player.
studio = Audio information
details = Details
overview = Overview
studio-block = { $ms } ms

decoder = Decoder
source = Source
unknown = Not reported
stereo = Stereo
mono-mix = Mono mix
channels = { $count } channels
buffer = Buffered ahead
resampler = Resampler
conversion = { $from } → { $to }
fft = Rubato FFT
unchanged = Original sample rate
processing = Processing
pcm = 32-bit float
leveling = Loudness leveling
replaygain = ReplayGain
preamp = ReplayGain preamp
track-tag = Track tag
album-tag = Album tag
eq = Equalizer
eq-preamp = EQ preamp
ambient = Ambient sounds
bands = { $count ->
    [one] One adjusted band
   *[other] { $count } adjusted bands
    }
mix = Channel mix
idle = Idle
limiter = Limiter
on = On
volume = Volume
muted = Muted
percent = { $value }%
slider = Volume setting
target = Target gain
output = Output
device-rate = Device rate
stream-format = Stream format
float = { $bits }-bit float
integer = { $bits }-bit integer
callback = Output block
frames = { $frames } frames · { $ms } ms
dither = Player dither
unneeded = Not needed
speakers = Speakers
headphones = Headphones
bluetooth = Bluetooth
usb = USB
hdmi = HDMI
cast = Cast
remote = Processing and volume are not reported by the receiver.
changed = Changed by Aurestia
settings = Adjustments
