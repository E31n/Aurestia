# Bookmarks across your songs.

title = Bookmarks
count = { $count ->
    [one] { $count } bookmark
   *[other] { $count } bookmarks
}
add = Add bookmark
filter-label = Show bookmarks
filter-all = All songs
filter-current = Current song

empty-title = No bookmarks yet
empty-help = Save a moment or note while listening to jump straight back to it later.

jump = Jump to { $label } at { $time }
edit = Edit bookmark
delete = Delete bookmark
save = Save
cancel = Cancel

form-add-title = Add bookmark
form-edit-title = Edit bookmark
label-field = Bookmark name
label-placeholder = Chorus, guitar solo, quote…
note-field = Note
note-placeholder = Optional note about this moment
default-label = Bookmark at { $time }

deleted = Removed “{ $label }”
undo = Undo
unknown-track = Song #{ $id }
range-span = { $start } – { $end }
