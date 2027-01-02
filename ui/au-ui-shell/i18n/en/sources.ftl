# Sources manager and first-start onboarding.
# Note: `insecure` is defined in crates/au-engine/src/handlers/sources/notices.en.ftl.

page-title = Sources
page-subtitle = { $local } local · { $remote } remote
settings-label = Music sources
settings-help = Add, edit, scan, or remove folders, Navidrome / Subsonic servers, Jellyfin servers, and plugins.

add-source = Add source
libraries-all = All music libraries
libraries-selected = Selected libraries ({ $count })
libraries-choose = Choose libraries
libraries-loading = Loading music libraries…
libraries-failed = Could not load music libraries. Check the connection and try again.
libraries-empty = No music libraries are available.
libraries-apply = Apply and rescan
libraries-reset = Use all libraries
libraries-hint = Choose at least one library. Selecting all includes future libraries.
libraries-stale = A saved library is unavailable. Choose again or use all libraries.
add-source-title = Add a source
choose-kind-help = Where is your music?

kind-local = Folder on this computer
kind-local-short = Local folder
kind-local-help = Scan one or more music folders.
kind-subsonic = Navidrome / Subsonic
kind-subsonic-help = Also supports Gonic and OpenSubsonic.
kind-jellyfin = Jellyfin
kind-jellyfin-help = Choose music libraries on your server.
kind-plugin = Plugin address
kind-plugin-help = Enter the URL of an HTTP plugin.

empty-title = No music sources yet
empty-help = Add a folder, connect a music server, or enter a plugin address.

track-count = { $count ->
    [one] 1 song
   *[other] { $count } songs
}

state-off = Turned off
state-idle = Up to date
state-syncing = Scanning…
state-syncing-done = Scanning { $done }…
state-syncing-progress = Scanning { $done } of { $total }
state-offline = Offline
state-needs-login = Sign-in needed
state-failed = Failed: { $reason }
state-unknown = Unknown state

last-read = Last read { $time }
last-read-never = Never read yet
last-read-now = Read just now
last-read-minutes = Read { $count ->
    [one] a minute ago
   *[other] { $count } minutes ago
}
last-read-hours = Read { $count ->
    [one] an hour ago
   *[other] { $count } hours ago
}
last-read-days = Read { $count ->
    [one] yesterday
   *[other] { $count } days ago
}

show-details = Show details for { $name }
hide-details = Hide details for { $name }
sign-in = Sign in
fix = Check settings
unencrypted = Unencrypted connection
toggle-label = Enable { $name }
menu-label = Actions for { $name }
menu-rescan = Scan again
menu-full-scan = Full scan
menu-edit = Edit
menu-move-up = Move up (higher priority)
menu-move-down = Move down (lower priority)
menu-remove = Remove
cancel-scan = Cancel scan

folder-add = Add folder
folder-remove = Remove folder { $path }
folder-empty = Choose at least one folder to add.
folder-name-default = Local music
opened-files = Opened files
opened-files-help = Files opened individually from your file manager.
pick-folder-prompt = Choose music folders
pick-folder-failed = The folder dialog could not be opened.
pick-folder-choose = Choose folders

remove-title = Remove { $name }?
remove-help = Its songs will leave your library. Your files on disk or on your server will stay untouched.
remove-cancel = Cancel
remove-confirm = Remove source

form-edit-title = Edit { $name }
form-name-label = Name
form-name-placeholder = Optional display name
form-address-label = Server address
form-address-placeholder = https://music.example.com
form-plugin-address-placeholder = https://plugin.example.com
form-username-label = User name
form-username-placeholder = Your account name
form-password-label = Password
form-password-placeholder = Your password
form-password-keep = Leave blank to keep the password for this server and account
form-token-label = Access key (optional)
form-token-placeholder = Paste key if required
form-save = Save
form-add = Add
form-cancel = Cancel
form-test-again = Test again
form-testing = Testing connection…
form-test-hint = Enter a server address to test the connection.
form-test = Test connection
form-test-ready = Connected to { $name } ({ $latency } ms)
form-test-ready-version = Connected to { $name } { $version } ({ $latency } ms)
form-capabilities-title = What this source can do

url-assumed-https = Assuming { $url }. Add http:// if your server does not use HTTPS.
url-invalid-scheme = Use an http:// or https:// address.
url-invalid = Enter a valid server address without a password, query, or fragment.

cert-title = Unknown server certificate
cert-fingerprint-label = SHA-256 fingerprint
cert-trust = Trust it
cert-trusted = Trusted certificate saved for this source.

web-local-title = Folders in the browser
web-local-help = Browsers do not allow web apps to watch local folders automatically. Connect a Navidrome / Subsonic server, Jellyfin server, or plugin instead, or use the desktop app for folders on this computer.
web-local-switch = Connect a server instead

cap-indexable = Library sync
cap-live-search = Live search
cap-likes = Likes
cap-ratings = Ratings
cap-playlists-read = Read playlists
cap-playlists-write = Edit playlists
cap-lyrics = Lyrics
cap-word-lyrics = Word-synced lyrics
cap-similar = Similar songs
cap-report = Play history
cap-transcode = Transcoding
cap-queue-sync = Queue sync
cap-change-feed = Live updates

error-offline = Could not reach the server.
error-offline-next = Check your network connection and make sure the server is running.
error-timeout = The server took too long to respond.
error-timeout-next = Verify the address and port, wait a moment, and try again.
error-unauthorized = Sign-in failed: wrong user name or password.
error-unauthorized-next = Check your user name and password, then try again.
error-permission-denied = Access was denied by the server.
error-permission-denied-next = Make sure your account has permission to browse music on this server.
error-not-found = No server was found at that address.
error-not-found-next = Check the address, port, and any path prefix like /music.
error-unsupported = This server or version is not supported.
error-unsupported-next = Check that you chose the right source kind or update the server.
error-rate-limited = Too many requests were sent.
error-rate-limited-next = Wait a moment and try again.
error-rate-limited-wait = Wait { $seconds } seconds and try again.
error-conflict = This source conflicts with an existing entry.
error-conflict-next = Check whether this source is already added or try a different name.
error-invalid-input = The address or settings are not valid.
error-invalid-input-next = Remove any embedded password, query string, or fragment from the address.
error-media-unplayable = The source could not provide playable audio.
error-media-unplayable-next = Check the server transcoding settings or file formats.
error-device-unavailable = That folder or drive is not available.
error-device-unavailable-next = Make sure the drive is connected and try again.
error-storage-full = There is not enough storage space.
error-storage-full-next = Free up some space and try again.
error-corrupt = The server sent a response that could not be read.
error-corrupt-next = Check that this address points to a compatible server or plugin.
error-internal = Something went wrong while checking this source.
error-internal-next = Try again in a moment.
error-certificate = The server uses an unknown or self-signed certificate.
error-certificate-next = Check the fingerprint below against your server, then choose Trust it to continue.
error-blocked-by-browser = The browser blocked this connection.
error-blocked-by-browser-next = Enable CORS on the server, use HTTPS on an HTTPS page, or use the desktop app.
error-unknown = The connection failed for an unexpected reason.
error-unknown-next = Check the address and server status, then try again.

onboarding-place-title = Where should Aurestia keep its files?
onboarding-place-subtitle = The library, downloads, lobbies, plugins and cached covers go here. Pick a drive with enough space, or keep the standard folder. You can move it later in Settings.

onboarding-title = Where is your music?
onboarding-subtitle = You can always add or change sources later.
onboarding-way-local = On this computer
onboarding-way-local-help = Play files stored in folders on this device.
onboarding-way-server = On my server
onboarding-way-server-help = Connect Navidrome / Subsonic, Jellyfin, or a plugin.
onboarding-way-both = Both
onboarding-way-both-help = Combine local folders with your music server.

onboarding-back = Back
onboarding-skip-local = Continue to server
onboarding-step-local-title = Choose your music folders
onboarding-step-local-help = Select one or more folders. Your files stay right where they are.
onboarding-step-server-title = Connect your server
onboarding-step-server-help = Enter your server details. We will check the connection automatically.
onboarding-step-both-local = Step 1 of 2 · Folders on this computer
onboarding-step-both-server = Step 2 of 2 · Your music server

onboarding-look-title = Make it yours
onboarding-look-subtitle = Pick a skin and a scene for your home screen. Your music is already being scanned in the background.
onboarding-skins-label = Skin
onboarding-scenes-label = Scene
onboarding-skin-plain = Plain
onboarding-scene-default = Default
onboarding-finish = Start listening
