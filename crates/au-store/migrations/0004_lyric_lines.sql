-- The lines of the lyrics as au-lyrics read them, for the search: one `ms<TAB>text` each, nothing before the tab without a time.
ALTER TABLE lyrics ADD COLUMN lines TEXT NOT NULL DEFAULT '';
