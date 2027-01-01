import { execFileSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import sitemap from '@astrojs/sitemap';
import starlight from '@astrojs/starlight';
import icon from 'astro-icon';
import { defineConfig } from 'astro/config';

// The Pages workflow passes its own --site and --base. Vercel names its domain here.
const vercelHost = process.env.VERCEL_PROJECT_PRODUCTION_URL;

let base = '/';

/** The date of the last commit to the page's source, or nothing when Git cannot say. */
function lastChanged(url) {
  const path = new URL(url).pathname.slice(base.length).replace(/^\/|\/$/g, '');
  const file = [`${path || 'index'}.mdx`, `${path}/index.mdx`]
    .map((name) => `src/content/docs/${name}`)
    .find((name) => existsSync(name));
  if (!file) return undefined;
  try {
    return execFileSync('git', ['log', '-1', '--format=%cI', '--', file], { encoding: 'utf8' }).trim() || undefined;
  } catch {
    return undefined;
  }
}

export default defineConfig({
  site: vercelHost ? `https://${vercelHost}` : 'https://e31n.github.io',
  trailingSlash: 'ignore',
  integrations: [
    {
      name: 'aurestia-site',
      hooks: {
        'astro:config:setup': ({ command, injectRoute }) => {
          // The share card is photographed from the dev server and never published as a page.
          if (command === 'dev') injectRoute({ pattern: '/og-card', entrypoint: './src/og/OgCard.astro' });
        },
        'astro:config:done': ({ config }) => {
          base = config.base;
        },
      },
    },
    sitemap({
      serialize: (item) => ({ ...item, lastmod: lastChanged(item.url) }),
    }),
    icon({
      include: {
        solar: ['*'],
      },
    }),
    starlight({
      title: 'Aurestia',
      description:
        'Free, open-source music player for Windows, Linux, macOS, Android and the web, with a home screen you can rebuild.',
      logo: {
        src: './src/assets/brand/aurestia.svg',
        alt: 'Aurestia logo',
      },
      favicon: '/favicon.svg',
      editLink: {
        baseUrl: 'https://github.com/E31n/Aurestia/edit/develop/site/',
      },
      social: [
        {
          icon: 'github',
          label: 'GitHub',
          href: 'https://github.com/E31n/Aurestia',
        },
        {
          icon: 'youtube',
          label: 'YouTube',
          href: 'https://www.youtube.com/@ThunderBlazeV',
        },
      ],
      routeMiddleware: './src/routeData.ts',
      customCss: ['./src/styles/custom.css'],
      components: {
        Hero: './src/components/Hero.astro',
        Footer: './src/components/Footer.astro',
      },
      sidebar: [
        {
          label: 'Getting Started',
          items: [
            { label: 'Overview', slug: 'docs' },
            { label: 'Installation & Downloads', slug: 'docs/install' },
            { label: 'Features Guide', slug: 'docs/features' },
            { label: 'Screenshots Gallery', slug: 'docs/screenshots' },
          ],
        },
        {
          label: 'Listening Guides',
          items: [
            { label: 'Navidrome & Subsonic', slug: 'docs/navidrome' },
            { label: 'Jellyfin', slug: 'docs/jellyfin' },
            { label: 'Synced Lyrics & Romaji', slug: 'docs/lyrics' },
          ],
        },
        {
          label: 'Technical Guides',
          items: [
            { label: 'Architecture', slug: 'docs/architecture' },
            { label: 'Web, Relay & Self-Hosting', slug: 'docs/deploy' },
            { label: 'Arch Linux & AUR', slug: 'docs/aur' },
          ],
        },
        {
          label: 'Project & Releases',
          items: [
            { label: 'v0.1.1 stable', slug: 'docs/release-v0-1-1' },
            { label: 'v0.1.0 stable', slug: 'docs/release-v0-1-0' },
            { label: 'v0.0.4 alpha', slug: 'docs/release-v0-0-4' },
            { label: 'Release Notes v0.0.3', slug: 'docs/release-v0-0-3' },
            { label: 'Release Notes v0.0.2', slug: 'docs/release-v0-0-2' },
            { label: 'Release Notes v0.0.1', slug: 'docs/release-v0-0-1' },
            { label: 'Releasing & Contributing', slug: 'docs/releasing' },
          ],
        },
        {
          label: 'Legal & Notices',
          items: [
            { label: 'Privacy Policy', slug: 'privacy' },
            { label: 'Terms & Conditions', slug: 'terms' },
            { label: 'License & Notices', slug: 'license' },
          ],
        },
        {
          label: 'Links',
          items: [
            {
              label: 'Releases ↗',
              link: 'https://github.com/E31n/Aurestia/releases',
              attrs: { target: '_blank', rel: 'noopener noreferrer' },
            },
            {
              label: 'Issue Tracker ↗',
              link: 'https://github.com/E31n/Aurestia/issues',
              attrs: { target: '_blank', rel: 'noopener noreferrer' },
            },
            {
              label: 'YouTube ↗',
              link: 'https://www.youtube.com/@ThunderBlazeV',
              attrs: { target: '_blank', rel: 'noopener noreferrer' },
            },
            {
              label: 'Support on Ko-fi ↗',
              link: 'https://ko-fi.com/thunderblaze',
              attrs: { target: '_blank', rel: 'noopener noreferrer' },
            },
          ],
        },
      ],
    }),
  ],
});
