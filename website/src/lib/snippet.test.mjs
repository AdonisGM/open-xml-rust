import assert from 'node:assert/strict';
import { mkdtempSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { describe, it } from 'node:test';
import { fileURLToPath } from 'node:url';

import { dedent, extractRegion, findSnippetUses, languageOf, loadSnippet, resolveInRoot } from './snippet.mjs';

const REPO_ROOT = fileURLToPath(new URL('../../../', import.meta.url));
const DOCS_DIR = fileURLToPath(new URL('../content/docs/', import.meta.url));

const SOURCE = [
	'use a::b;',
	'',
	'fn main() {',
	'    // ANCHOR: outer',
	'    let x = 1;',
	'',
	'    // ANCHOR: inner',
	'    if x > 0 {',
	'        println!("{x}");',
	'    }',
	'    // ANCHOR_END: inner',
	'    // ANCHOR_END: outer',
	'}',
].join('\n');

describe('extractRegion', () => {
	it('returns a region dedented, without its markers', () => {
		assert.equal(extractRegion(SOURCE, 'inner'), 'if x > 0 {\n    println!("{x}");\n}');
	});

	it('drops the markers of nested regions and keeps inner blank lines', () => {
		assert.equal(
			extractRegion(SOURCE, 'outer'),
			'let x = 1;\n\nif x > 0 {\n    println!("{x}");\n}',
		);
	});

	it('returns the whole source without markers when no region is given', () => {
		for (const region of [undefined, null, '']) {
			const code = extractRegion(SOURCE, region);
			assert.ok(!code.includes('ANCHOR'));
			assert.ok(code.startsWith('use a::b;\n\nfn main() {\n    let x = 1;'));
			assert.ok(code.endsWith('    }\n}'));
		}
	});

	it('trims blank lines around the region', () => {
		const src = '// ANCHOR: r\n\n  a\n\n  b\n\n// ANCHOR_END: r';
		assert.equal(extractRegion(src, 'r'), 'a\n\nb');
	});

	it('normalises CRLF and CR line endings', () => {
		assert.equal(extractRegion('// ANCHOR: r\r\n  a\r\n  b\r\n// ANCHOR_END: r\r\n', 'r'), 'a\nb');
		assert.equal(extractRegion('// ANCHOR: r\r  a\r// ANCHOR_END: r', 'r'), 'a');
	});

	it('accepts markers without a space after the slashes', () => {
		assert.equal(extractRegion('//ANCHOR: r\nx\n//ANCHOR_END: r', 'r'), 'x');
	});

	it('does not confuse regions whose names share a prefix', () => {
		const src = '// ANCHOR: a\none\n// ANCHOR_END: a\n// ANCHOR: ab\ntwo\n// ANCHOR_END: ab';
		assert.equal(extractRegion(src, 'a'), 'one');
		assert.equal(extractRegion(src, 'ab'), 'two');
	});

	it('names the origin in every error', () => {
		assert.throws(() => extractRegion(SOURCE, 'missing', 'x.rs'), /^Error: x\.rs: no "\/\/ ANCHOR: missing"/);
	});

	it('rejects a region that appears twice', () => {
		const src = '// ANCHOR: r\na\n// ANCHOR_END: r\n// ANCHOR: r\nb\n// ANCHOR_END: r';
		assert.throws(() => extractRegion(src, 'r', 'f'), /appears 2 times/);
	});

	it('rejects a region without an end marker', () => {
		assert.throws(() => extractRegion('// ANCHOR: r\na\n', 'r', 'f'), /no matching "\/\/ ANCHOR_END: r"/);
	});

	it('rejects an end marker that only precedes the start', () => {
		assert.throws(() => extractRegion('// ANCHOR_END: r\n// ANCHOR: r\na', 'r', 'f'), /no matching/);
	});

	it('rejects an empty region and an empty file', () => {
		assert.throws(() => extractRegion('// ANCHOR: r\n\n   \n// ANCHOR_END: r', 'r', 'f'), /region "r" is empty/);
		assert.throws(() => extractRegion('\n\n', undefined, 'f'), /file is empty/);
	});
});

describe('dedent', () => {
	it('ignores blank lines when measuring indentation', () => {
		assert.deepEqual(dedent(['    a', '', '      b', '  ']), ['a', '', '  b', '']);
	});

	it('handles no lines', () => {
		assert.deepEqual(dedent([]), []);
	});
});

describe('resolveInRoot', () => {
	const root = path.resolve('/repo');

	it('resolves paths inside the root', () => {
		assert.equal(resolveInRoot(root, 'crates/a/examples/x.rs'), path.join(root, 'crates/a/examples/x.rs'));
		assert.equal(resolveInRoot(root, './crates/../README.md'), path.join(root, 'README.md'));
	});

	it('refuses paths that leave the root', () => {
		assert.throws(() => resolveInRoot(root, '../etc/passwd'), /outside the repository root/);
		assert.throws(() => resolveInRoot(root, 'crates/../../x'), /outside the repository root/);
		assert.throws(() => resolveInRoot(root, '.'), /outside the repository root/);
	});

	it('refuses absolute and missing paths', () => {
		assert.throws(() => resolveInRoot(root, '/repo/README.md'), /relative to the repository root/);
		assert.throws(() => resolveInRoot(root, ''), /a file path is required/);
		assert.throws(() => resolveInRoot(root, undefined), /a file path is required/);
	});
});

describe('loadSnippet', () => {
	it('reads a region from a file', () => {
		const dir = mkdtempSync(path.join(tmpdir(), 'snippet-'));
		writeFileSync(path.join(dir, 'a.rs'), 'x\n// ANCHOR: r\n  y\n// ANCHOR_END: r\n');
		assert.equal(loadSnippet(dir, 'a.rs', 'r'), 'y');
		assert.equal(loadSnippet(dir, 'a.rs'), 'x\n  y');
	});

	it('reports a missing file with its path', () => {
		const dir = mkdtempSync(path.join(tmpdir(), 'snippet-'));
		assert.throws(() => loadSnippet(dir, 'nope.rs'), /^Error: nope\.rs: cannot be read \(ENOENT\)/);
	});

	it('reads the real examples of the repository', () => {
		const code = loadSnippet(REPO_ROOT, 'crates/openxml/examples/all_formats.rs', 'word');
		assert.ok(code.startsWith('let mut doc = Document::new();'));
		assert.ok(code.endsWith('doc.save(dir.join("sales.docx"))?;'));
	});
});

describe('languageOf', () => {
	it('maps known extensions and falls back to the extension', () => {
		assert.equal(languageOf('a/b.rs'), 'rust');
		assert.equal(languageOf('Cargo.toml'), 'toml');
		assert.equal(languageOf('x.SH'), 'bash');
		assert.equal(languageOf('x.py'), 'py');
		assert.equal(languageOf('Makefile'), 'text');
	});
});

describe('findSnippetUses', () => {
	it('finds self-closing and open tags with their attributes', () => {
		const mdx = [
			'<Snippet file="a.rs" region="one" />',
			'text <Snippet region="two" file="b.rs"/>',
			'<Snippet file="c.rs" title="C" />',
			'<Snippet\n  file="d.rs"\n  region="four"\n/>',
		].join('\n');
		assert.deepEqual(findSnippetUses(mdx), [
			{ file: 'a.rs', region: 'one' },
			{ file: 'b.rs', region: 'two' },
			{ file: 'c.rs', region: undefined },
			{ file: 'd.rs', region: 'four' },
		]);
	});

	it('ignores other components', () => {
		assert.deepEqual(findSnippetUses('<SnippetList file="x" /><Code code="y" />'), []);
	});
});

describe('documentation pages', () => {
	const pages = [];
	const walk = (dir) => {
		for (const entry of readdirSync(dir, { withFileTypes: true })) {
			const full = path.join(dir, entry.name);
			if (entry.isDirectory()) walk(full);
			else if (/\.mdx?$/.test(entry.name)) pages.push(full);
		}
	};
	walk(DOCS_DIR);

	it('exist', () => {
		assert.ok(pages.length > 0);
	});

	it('only use snippets that resolve', () => {
		let count = 0;
		for (const page of pages) {
			for (const use of findSnippetUses(readFileSync(page, 'utf8'))) {
				count++;
				assert.doesNotThrow(
					() => loadSnippet(REPO_ROOT, use.file, use.region),
					`${path.relative(DOCS_DIR, page)}: ${use.file}#${use.region ?? ''}`,
				);
			}
		}
		assert.ok(count > 0, 'no snippets found in the pages');
	});

	it('show no hand-written Rust code blocks', () => {
		for (const page of pages) {
			const text = readFileSync(page, 'utf8');
			assert.ok(
				!/^```rust/m.test(text),
				`${path.relative(DOCS_DIR, page)}: Rust code belongs in examples/ and is shown with <Snippet>`,
			);
		}
	});
});
