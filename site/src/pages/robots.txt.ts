import type { APIRoute } from 'astro';

// Crawlers read robots.txt only at the root of a host. Under a project path such as /Aurestia/
// this file has no effect, and it starts working when the site moves to its own domain.
export const GET: APIRoute = ({ site }) => {
  const sitemap = new URL(`${import.meta.env.BASE_URL.replace(/\/$/, '')}/sitemap-index.xml`, site);
  return new Response(`User-agent: *\nAllow: /\n\nSitemap: ${sitemap.href}\n`);
};
