import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { describe, it } from 'node:test';

import { checkSite, linksIn, pageUrl, resolveLink } from './links.mjs';

const BASE = '/open-xml-rust';

describe('pageUrl', () => {
	const dist = path.resolve('/site/dist');
	it('maps index files to directory URLs', () => {
		assert.equal(pageUrl(dist, path.join(dist, 'index.html'), BASE), '/open-xml-rust/');
		assert.equal(pageUrl(dist, path.join(dist, 'guides/word/index.html'), BASE), '/open-xml-rust/guides/word/');
	});
	it('keeps other file names', () => {
		assert.equal(pageUrl(dist, path.join(dist, '404.html'), BASE), '/open-xml-rust/404.html');
	});
});

describe('resolveLink', () => {
	const page = '/open-xml-rust/guides/word/';

	it('skips external links, other protocols and fragments', () => {
		for (const href of ['https://example.com/', 'mailto:a@b.c', 'data:image/png;base64,xx', '//cdn.example/x.js', '#top', '']) {
			assert.equal(resolveLink(href, page, BASE), null, href);
		}
	});

	it('resolves relative links against the page', () => {
		assert.deepEqual(resolveLink('../excel/', page, BASE), { path: 'guides/excel/index.html' });
		assert.deepEqual(resolveLink('../../', page, BASE), { path: 'index.html' });
		assert.deepEqual(resolveLink('../excel/#cells', page, BASE), { path: 'guides/excel/index.html' });
		assert.deepEqual(resolveLink('../excel/?q=1', page, BASE), { path: 'guides/excel/index.html' });
	});

	it('resolves absolute links inside the base', () => {
		assert.deepEqual(resolveLink('/open-xml-rust/_astro/a.css', page, BASE), { path: '_astro/a.css' });
		assert.deepEqual(resolveLink('/open-xml-rust/', page, BASE), { path: 'index.html' });
		assert.deepEqual(resolveLink('/open-xml-rust/api/openxml/', page, BASE), { path: 'api/openxml/index.html' });
	});

	it('rejects absolute links that ignore the base', () => {
		assert.match(resolveLink('/guides/excel/', page, BASE).error, /outside the base path/);
		assert.match(resolveLink('/open-xml-rustacean/', page, BASE).error, /outside the base path/);
		assert.match(resolveLink('../../../', page, BASE).error, /outside the base path/);
	});

	it('decodes entities and percent-encoding', () => {
		assert.deepEqual(resolveLink('../a%20b/', page, BASE), { path: 'guides/a b/index.html' });
		assert.deepEqual(resolveLink('x/?a=1&amp;b=2', page, BASE), { path: 'guides/word/x/index.html' });
		assert.match(resolveLink('%E0%A4%A', page, BASE).error, /malformed/);
	});
});

describe('linksIn', () => {
	it('collects href and src attributes', () => {
		const html = '<a href="a/">x</a><img src="b.png" alt=""><link rel="x" href="/c.css"><div data-href="no">';
		assert.deepEqual(linksIn(html), ['a/', 'b.png', '/c.css']);
	});
});

describe('checkSite', () => {
	function site(files) {
		const dist = mkdtempSync(path.join(tmpdir(), 'links-'));
		for (const [rel, content] of Object.entries(files)) {
			mkdirSync(path.dirname(path.join(dist, rel)), { recursive: true });
			writeFileSync(path.join(dist, rel), content);
		}
		return dist;
	}

	it('passes when every internal link resolves', () => {
		const dist = site({
			'index.html': '<a href="guides/word/">w</a><a href="https://x.y/">e</a><link href="/open-xml-rust/s.css">',
			'guides/word/index.html': '<a href="../../">home</a><a href="../word">no slash</a><a href="#t">t</a>',
			's.css': '',
		});
		const { problems, checked } = checkSite(dist, BASE);
		assert.deepEqual(problems, []);
		assert.equal(checked, 4);
	});

	it('reports missing pages, missing files and links outside the base', () => {
		const dist = site({
			'index.html': '<a href="guides/nope/">x</a><img src="missing.png"><a href="/guides/word/">y</a>',
		});
		const { problems } = checkSite(dist, BASE);
		assert.equal(problems.length, 3);
		assert.match(problems[0], /guides\/nope\/: no such page/);
		assert.match(problems[1], /missing\.png: no such page/);
		assert.match(problems[2], /\/guides\/word\/: outside the base path/);
	});

	it('skips ignored prefixes', () => {
		const dist = site({ 'index.html': '<a href="api/openxml/">api</a>' });
		assert.deepEqual(checkSite(dist, BASE, ['api/']).problems, []);
		assert.equal(checkSite(dist, BASE).problems.length, 1);
	});
});
