// Fails when a page of the built site links to a page or file that does not
// exist. Usage: node scripts/check-links.mjs [dist]
import { fileURLToPath } from 'node:url';
import path from 'node:path';

import { checkSite } from '../src/lib/links.mjs';

const BASE = '/open-xml-rust';
// The API reference is produced by rustdoc and copied in when the site is deployed.
const IGNORE = ['api/'];

const dist = path.resolve(process.argv[2] ?? fileURLToPath(new URL('../dist', import.meta.url)));
const { problems, checked } = checkSite(dist, BASE, IGNORE);
for (const p of problems) console.error(`broken link: ${p}`);
if (problems.length > 0) {
	console.error(`${problems.length} broken link(s)`);
	process.exit(1);
}
if (checked === 0) {
	console.error(`no internal links found in ${dist}; is the site built?`);
	process.exit(1);
}
console.log(`${checked} internal links checked, none broken`);
