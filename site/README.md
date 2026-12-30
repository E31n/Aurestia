# Aurestia Website & Wiki (`site/`)

The landing page, documentation wiki, and legal pages for **Aurestia**, built with [Astro](https://astro.build/) and [Starlight](https://starlight.astro.build/) (the same generator stack used by [kando.menu](https://kando.menu/)).

- Zero analytics, zero cookies, zero external CDN font requests (Starlight's theme toggle uses `localStorage` under `starlight-theme` only).
- Built-in Pagefind search (<kbd>Ctrl</kbd>+<kbd>K</kbd> / <kbd>/</kbd>), sidebar navigation, table of contents, prev/next pagination, dark/light mode toggle, and responsive mobile drawer.
- Markdown/MDX docs live in `src/content/docs/` so adding or editing wiki pages requires no HTML boilerplate.

## Local development

```sh
cd site
npm install
npm run dev
```

Build and preview the production output locally:

```sh
npm run build
npm run preview
```

Run Astro type and content checks:

```sh
npm run check
```

## GitHub Pages

Run **Deploy docs site** from the Actions tab on the published branch. Its defaults target [Aurestia on GitHub Pages](https://e31n.github.io/Aurestia/). The build uses Astro’s base path for assets and navigation, then adjusts root-relative links in the rendered guides, hero and footer. For a custom domain hosted at the root, enter the new origin and use `/` as the base path.

## Deploy on Vercel

1. Import `E31n/Aurestia` into Vercel.
2. Set **Root Directory** to `site`.
3. Vercel reads `site/vercel.json` automatically:
   - **Framework Preset:** Astro
   - **Build Command:** `npm run build`
   - **Output Directory:** `dist`
4. Deploy. `site/vercel.json` enables `cleanUrls` and adds security headers (`X-Content-Type-Options`, `Referrer-Policy`, `X-Frame-Options`).

Because the output is pure static HTML/CSS/JS in `dist/`, it also deploys cleanly to Netlify, Cloudflare Pages, or GitHub Pages.

## Structure

- `astro.config.mjs` — Site metadata, sidebar structure, theme CSS, component overrides.
- `src/content/docs/index.mdx` — Landing page (`template: splash`).
- `src/content/docs/docs/` — Wiki guides and versioned release notes. Keep upcoming notes separate from published downloads.
- `src/content/docs/privacy.mdx`, `terms.mdx`, `license.mdx` — Privacy Policy, Terms & Conditions, and License & Notices.
- `src/components/` — Kando-inspired landing showcase components, interactive `LobbyShowcase`, `Lightbox`, `Hero`, and `Footer`.
- `src/styles/custom.css` — Signal frosted-glass dark/light palette with warm gold accent (`#E9B44C`).
- `src/assets/screenshots/` — Optimized real desktop screenshots copied from `docs/screenshots/`.
- `public/favicon.svg`, `public/favicon.ico` — Aurestia brand icon and favicon.

## Updating downloads

Point the hero and landing page to [GitHub Releases](https://github.com/E31n/Aurestia/releases). Keep the release notes, sidebar and installation guide in sync with the stable version. Only name downloadable packages after checking the published assets and checksums.

Keep the first alpha under [v0.0.1](src/content/docs/docs/release-v0-0-1.mdx), even though its files still display 0.1.0. The [v0.1.0 page](src/content/docs/docs/release-v0-1-0.mdx) covers the later stable release.
