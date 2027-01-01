// Search and share metadata for every page. Titles and descriptions come from each page's frontmatter.
import { defineRouteMiddleware } from '@astrojs/starlight/route-data';

const REPOSITORY = 'https://github.com/E31n/Aurestia';
const OG_ALT = 'Aurestia, an open-source music player, beside an engraved record drawn as an astrolabe';

export const onRequest = defineRouteMiddleware((context) => {
  const { starlightRoute: route } = context.locals;
  const { head } = route;
  const publicUrl = (path: string) =>
    new URL(`${import.meta.env.BASE_URL.replace(/\/$/, '')}/${path}`, context.site).href;
  const meta = (name: string, content: string) => head.push({ tag: 'meta', attrs: { name, content } });
  const property = (name: string, content: string) => {
    const existing = head.find((item) => item.attrs?.property === name);
    if (existing) existing.attrs = { ...existing.attrs, content };
    else head.push({ tag: 'meta', attrs: { property: name, content } });
  };

  if (route.id === '404') {
    meta('robots', 'noindex');
    return;
  }

  const isHome = route.id === '';
  const title = head.find((item) => item.tag === 'title')?.content ?? route.entry.data.title;
  const description = route.entry.data.description ?? '';
  const url = String(head.find((item) => item.attrs?.rel === 'canonical')?.attrs?.href ?? context.url.href);
  const image = publicUrl('og.png');

  meta('robots', 'max-image-preview:large');
  meta('theme-color', '#05040a');
  property('og:title', title);
  property('og:type', isHome ? 'website' : 'article');
  property('og:image', image);
  property('og:image:type', 'image/png');
  property('og:image:width', '1200');
  property('og:image:height', '630');
  property('og:image:alt', OG_ALT);
  meta('twitter:image', image);
  meta('twitter:image:alt', OG_ALT);
  head.push(
    // Google Search does not read SVG icons.
    { tag: 'link', attrs: { rel: 'icon', sizes: '48x48', href: publicUrl('favicon.ico') } },
    { tag: 'link', attrs: { rel: 'apple-touch-icon', sizes: '180x180', href: publicUrl('apple-touch-icon.png') } },
  );

  const home = publicUrl('');
  const ids = { site: `${home}#website`, app: `${home}#app`, author: `${home}#author` };
  const website = {
    '@type': 'WebSite',
    '@id': ids.site,
    name: 'Aurestia',
    url: home,
    inLanguage: 'en',
    publisher: { '@id': ids.author },
  };
  const author = {
    '@type': 'Person',
    '@id': ids.author,
    name: 'ThunderBlaze',
    url: 'https://www.youtube.com/@ThunderBlazeV',
  };

  const graph: object[] = [website, author];
  if (isHome) {
    graph.push({
      '@type': 'SoftwareApplication',
      '@id': ids.app,
      name: 'Aurestia',
      description,
      url: home,
      image,
      applicationCategory: 'MultimediaApplication',
      operatingSystem: 'Windows, Linux, macOS, Android 8.0 or newer, Web',
      offers: { '@type': 'Offer', price: '0', priceCurrency: 'USD' },
      isAccessibleForFree: true,
      license: 'https://www.gnu.org/licenses/gpl-3.0.html',
      downloadUrl: `${REPOSITORY}/releases`,
      installUrl: publicUrl('docs/install/'),
      softwareHelp: publicUrl('docs/'),
      author: { '@id': ids.author },
      sameAs: [REPOSITORY, 'https://aur.archlinux.org/packages/aurestia-bin'],
      featureList: [
        'Customizable lobby home screen with 13 themes',
        'Local files, Navidrome, OpenSubsonic and Jellyfin in one library',
        'Synced lyrics with romanization and translation',
        '18 music visualizers',
        'Ten-band equalizer with per-output profiles',
      ],
    });
  } else {
    const trail = [{ name: 'Aurestia', item: home }];
    if (route.id.startsWith('docs/')) trail.push({ name: 'Wiki', item: publicUrl('docs/') });
    trail.push({ name: route.entry.data.title, item: url });
    graph.push(
      {
        '@type': 'TechArticle',
        headline: route.entry.data.title,
        description,
        url,
        image,
        inLanguage: 'en',
        isPartOf: { '@id': ids.site },
        author: { '@id': ids.author },
      },
      {
        '@type': 'BreadcrumbList',
        itemListElement: trail.map((step, index) => ({ '@type': 'ListItem', position: index + 1, ...step })),
      },
    );
  }

  head.push({
    tag: 'script',
    attrs: { type: 'application/ld+json' },
    // "<" cannot close the script element early when written as an escape.
    content: JSON.stringify({ '@context': 'https://schema.org', '@graph': graph }).replace(/</g, '\\u003c'),
  });
});
