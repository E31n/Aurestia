import starlight from '@astrojs/starlight';
import icon from 'astro-icon';
import { defineConfig } from 'astro/config';

export default defineConfig({
  site: 'https://github.com/E31n/Aurestia',
  trailingSlash: 'ignore',
  integrations: [
    icon({
      include: {
        solar: ['*'],
      },
    }),
    starlight({
      title: 'Aurestia',
      description:
        'A music player with a completely rebuildable home screen. Rust core, GPUI on desktop and web, Jetpack Compose on Android.',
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
