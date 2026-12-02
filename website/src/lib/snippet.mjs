// Code samples on the documentation site are read from files of the
// repository (mostly `crates/*/examples/*.rs`, which `cargo test` compiles),
// never written by hand in the pages. A region of a file is delimited by
//
//     // ANCHOR: name
//     ...
//     // ANCHOR_END: name
//
// Every failure throws, so a renamed or deleted region breaks the build
// instead of silently publishing an empty or stale sample.

import { readFileSync } from 'node:fs';
import path from 'node:path';

const START = /^\s*\/\/\s*ANCHOR:\s*([\w-]+)\s*$/;
const END = /^\s*\/\/\s*ANCHOR_END:\s*([\w-]+)\s*$/;

const isMarker = (line) => START.test(line) || END.test(line);
const isBlank = (line) => line.trim() === '';

/** Removes the indentation shared by all non-blank lines. */
export function dedent(lines) {
	const indents = lines.filter((l) => !isBlank(l)).map((l) => l.length - l.trimStart().length);
	const cut = indents.length ? Math.min(...indents) : 0;
	return lines.map((l) => (isBlank(l) ? '' : l.slice(cut)));
}

/** Drops blank lines at the start and at the end. */
function trimBlankEnds(lines) {
	let start = 0;
	let end = lines.length;
	while (start < end && isBlank(lines[start])) start++;
	while (end > start && isBlank(lines[end - 1])) end--;
	return lines.slice(start, end);
}

/**
 * Returns the code of `region` in `source` (or the whole source when no
 * region is given), without anchor lines, dedented and trimmed.
 * `origin` names the source in error messages.
 */
export function extractRegion(source, region, origin = 'source') {
	const lines = source.replace(/\r\n?/g, '\n').split('\n');
	let body;
	if (region === undefined || region === null || region === '') {
		body = lines;
	} else {
		const starts = [];
		lines.forEach((line, i) => {
			const m = START.exec(line);
			if (m && m[1] === region) starts.push(i);
		});
		if (starts.length === 0) throw new Error(`${origin}: no "// ANCHOR: ${region}"`);
		if (starts.length > 1) throw new Error(`${origin}: "// ANCHOR: ${region}" appears ${starts.length} times`);
		const end = lines.findIndex((line, i) => {
			if (i <= starts[0]) return false;
			const m = END.exec(line);
			return m !== null && m[1] === region;
		});
		if (end === -1) throw new Error(`${origin}: "// ANCHOR: ${region}" has no matching "// ANCHOR_END: ${region}"`);
		body = lines.slice(starts[0] + 1, end);
	}
	const code = trimBlankEnds(dedent(body.filter((l) => !isMarker(l))));
	if (code.length === 0) {
		throw new Error(region ? `${origin}: region "${region}" is empty` : `${origin}: file is empty`);
	}
	return code.join('\n');
}

/** Resolves `file` against `root`, refusing paths that leave `root`. */
export function resolveInRoot(root, file) {
	if (typeof file !== 'string' || file === '') throw new Error('snippet: a file path is required');
	if (path.isAbsolute(file)) throw new Error(`${file}: use a path relative to the repository root`);
	const full = path.resolve(root, file);
	const rel = path.relative(root, full);
	if (rel === '' || rel.startsWith('..') || path.isAbsolute(rel)) {
		throw new Error(`${file}: outside the repository root`);
	}
	return full;
}

/** Reads `file` (relative to `root`) and returns the code of `region`. */
export function loadSnippet(root, file, region) {
	const full = resolveInRoot(root, file);
	let text;
	try {
		text = readFileSync(full, 'utf8');
	} catch (e) {
		throw new Error(`${file}: cannot be read (${e.code ?? e.message})`);
	}
	return extractRegion(text, region, file);
}

/** The syntax-highlighting language for a file name. */
export function languageOf(file) {
	const ext = path.extname(file).slice(1).toLowerCase();
	return { rs: 'rust', toml: 'toml', sh: 'bash', xml: 'xml', json: 'json' }[ext] ?? (ext || 'text');
}

/**
 * Finds the `<Snippet file="…" region="…" />` uses in an MDX page, so tests
 * can check every sample without building the site.
 */
export function findSnippetUses(mdx) {
	const uses = [];
	for (const tag of mdx.matchAll(/<Snippet\b([^>]*?)\/?>/g)) {
		const attr = (name) => {
			const m = new RegExp(`\\b${name}="([^"]*)"`).exec(tag[1]);
			return m ? m[1] : undefined;
		};
		uses.push({ file: attr('file'), region: attr('region') });
	}
	return uses;
}
