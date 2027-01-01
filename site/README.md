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
- `src/routeData.ts` — Share tags and structured data for every page.
- `src/og/OgCard.astro` — The share card, served only by the dev server.
- `public/og.png` — The photographed share card.
- `public/favicon.svg`, `public/favicon.ico`, `public/apple-touch-icon.png` — Made by `python tools/brand.py` from the repository root.

## Search and sharing

Give each page one topic. Set `description` in its frontmatter to one or two sentences of at most 160 characters. Add a `head` title when searchers would use different words from the heading. Link new guides from a related page and the sidebar.

After changing the hero illustration, start `npm run dev` and photograph the share card again:

```sh
chrome --headless=new --hide-scrollbars --force-prefers-reduced-motion --window-size=1200,630 --virtual-time-budget=6000 --screenshot=public/og.png http://localhost:4321/og-card
```

Google reads `robots.txt`, the site name and the favicon only from the root of a host. They apply once the site has its own domain. Until then, submit `https://e31n.github.io/Aurestia/sitemap-index.xml` in Google Search Console.

## Updating downloads

Point the hero and landing page to [GitHub Releases](https://github.com/E31n/Aurestia/releases). Keep the release notes, sidebar and installation guide in sync with the stable version. Only name downloadable packages after checking the published assets and checksums.

Keep the first alpha under [v0.0.1](src/content/docs/docs/release-v0-0-1.mdx), even though its files still display 0.1.0. The [v0.1.0 page](src/content/docs/docs/release-v0-1-0.mdx) covers the later stable release.
