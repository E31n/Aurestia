# Equaliser assets

The packer is original Aurestia code under GPL-3.0-only. No headphone data or manifest is bundled.
AutoEq's maintainer [clarified the licence scope](https://github.com/jaakkopasanen/AutoEq/issues/790)
as code only. Redistribution rights for the precomputed results remain unverified.
Users can import their own AutoEq parametric text directly.

## Optional local catalogue

For data with redistribution permission, run `python build.py REPOSITORY COMMIT MANIFEST OUTPUT`
outside the audio path. Supply a local repository, a full commit hash and a UTF-8 tab-separated
manifest without a header. Each row contains a unique key, model name, measurement author
and repository-relative path to a parametric text file at that commit. Use at most ten filters per file.
Keep the provenance, permission and commit hash with the manifest.

The output begins with an `AUEQ1` line and replaces the path in each row with tab-separated
AutoEq directives. Pass these UTF-8 bytes to `HeadphoneIndex::open`. A `.gz` suffix requests
gzip compression for transport. Decompress in the asset loader before opening the index.
