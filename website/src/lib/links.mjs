// Checks the internal links of the built site. Pages are served under a base
// path (`/open-xml-rust/` on GitHub Pages), and Markdown links are not
// rewritten by Astro, so a link written as `/guides/word/` would work in
// development and break once deployed. Running this on `dist/` after every
// build catches such links and links to pages that do not exist.

import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';

const PROTOCOL = /^[a-z][a-z\d+.-]*:/i;

/** The URL path a file of `dist/` is served at. */
export function pageUrl(distDir, file, base) {
	const rel = path.relative(distDir, file).split(path.sep).join('/');
	const url = rel === 'index.html' ? '' : rel.endsWith('/index.html') ? rel.slice(0, -'index.html'.length) : rel;
	return `${base}/${url}`;
}

/**
 * Resolves a link found on the page served at `pageUrlPath`. Returns null for
 * links that leave the site (other protocols, other hosts) or only change the
 * fragment, `{ error }` for links that escape the base path, and otherwise
 * `{ path }`, the file path relative to `dist/` that must exist.
 */
export function resolveLink(href, pageUrlPath, base) {
	const raw = href.replaceAll('&amp;', '&').trim();
	if (raw === '' || raw.startsWith('#') || raw.startsWith('//') || PROTOCOL.test(raw)) return null;
	const url = new URL(raw, `https://site.invalid${pageUrlPath}`);
	let pathname;
	try {
		pathname = decodeURIComponent(url.pathname);
	} catch {
		return { error: 'malformed percent-encoding' };
	}
	if (pathname !== `${base}/` && !pathname.startsWith(`${base}/`)) {
		return { error: `outside the base path ${base}/` };
	}
	let rel = pathname.slice(base.length + 1);
	if (rel === '' || rel.endsWith('/')) rel += 'index.html';
	return { path: rel };
}

/** `href` and `src` attribute values of an HTML document. */
export function linksIn(html) {
	return [...html.matchAll(/\s(?:href|src)="([^"]*)"/g)].map((m) => m[1]);
}

function exists(distDir, rel) {
	const full = path.join(distDir, rel);
	if (existsSync(full) && statSync(full).isFile()) return true;
	// A link without a trailing slash is redirected to the directory.
	return !path.extname(rel) && existsSync(path.join(full, 'index.html'));
}

function htmlFiles(dir) {
	const out = [];
	for (const entry of readdirSync(dir, { withFileTypes: true })) {
		const full = path.join(dir, entry.name);
		if (entry.isDirectory()) out.push(...htmlFiles(full));
		else if (entry.name.endsWith('.html')) out.push(full);
	}
	return out;
}

/**
 * Checks every page of `distDir`. Links whose path starts with one of
 * `ignore` (relative to the base, e.g. `api/`) are not checked: they are
 * produced by another tool when the site is deployed.
 */
export function checkSite(distDir, base, ignore = []) {
	const problems = [];
	let checked = 0;
	for (const file of htmlFiles(distDir)) {
		const page = pageUrl(distDir, file, base);
		for (const href of linksIn(readFileSync(file, 'utf8'))) {
			const target = resolveLink(href, page, base);
			if (target === null) continue;
			if (target.error) {
				problems.push(`${page}: ${href}: ${target.error}`);
				continue;
			}
			if (ignore.some((prefix) => target.path.startsWith(prefix))) continue;
			checked++;
			if (!exists(distDir, target.path)) problems.push(`${page}: ${href}: no such page or file`);
		}
	}
	return { problems, checked };
}
