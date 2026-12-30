// Astro prefixes generated assets and navigation. Literal links in MDX and
// custom components still start at the domain root, outside a Pages project.
import { readFile, readdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

const base = (process.env.BASE_PATH || '/').replace(/\/+$/, '');
if (!/^(?:\/[\w.-]+)*$/.test(base) || base.split('/').some(part => part === '.' || part === '..')) {
  throw new Error('Expected a Pages path such as /Aurestia/');
}

for (const file of await readdir('dist', { recursive: true })) {
  if (!file.endsWith('.html')) continue;
  const path = join('dist', file);
  const original = await readFile(path, 'utf8');
  // Leave fragment links, protocol-relative URLs, external hosts, examples
  // inside code blocks and already-prefixed URLs alone.
  const updated = original.replace(
    /(<a\b[^>]*?\shref=)(["'])(\/(?!\/)[^"']*)\2/gi,
    (link, attr, quote, url) => {
      if (!base || url === base || url.startsWith(base + '/')) return link;
      return attr + quote + base + url + quote;
    },
  );
  if (updated !== original) await writeFile(path, updated);
}
