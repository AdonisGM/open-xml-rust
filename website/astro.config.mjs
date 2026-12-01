// @ts-check
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

const REPOSITORY = 'https://github.com/AdonisGM/open-xml-rust';

// Code samples are read from the repository at build time (src/lib/snippet.mjs).
// The root is computed here, where import.meta.url is the real location of
// this file; inside bundled components it would point into the build output.
const REPO_ROOT = fileURLToPath(new URL('..', import.meta.url));

// https://astro.build/config
export default defineConfig({
	site: 'https://adonisgm.github.io',
	base: '/open-xml-rust',
	trailingSlash: 'always',
	vite: {
		define: { __REPO_ROOT__: JSON.stringify(REPO_ROOT) },
	},
	integrations: [
		starlight({
			title: 'open-xml-rust',
			description:
				'Office Open XML (ECMA-376) for Rust: Word, Excel and PowerPoint files on a typed model generated from the official schemas.',
			social: [{ icon: 'github', label: 'GitHub', href: REPOSITORY }],
			editLink: { baseUrl: `${REPOSITORY}/edit/main/website/` },
			lastUpdated: false,
			sidebar: [
				{
					label: 'Start here',
					items: [
						{ label: 'Installation', slug: 'getting-started/installation' },
						{ label: 'Quick start', slug: 'getting-started/quick-start' },
					],
				},
				{
					label: 'Guides',
					items: [
						{ label: 'Word (.docx)', slug: 'guides/word' },
						{ label: 'Excel (.xlsx)', slug: 'guides/excel' },
						{ label: 'PowerPoint (.pptx)', slug: 'guides/powerpoint' },
						{ label: 'Charts', slug: 'guides/charts' },
						{ label: 'Schema types', slug: 'guides/schema' },
					],
				},
				{
					label: 'Concepts',
					items: [{ label: 'Architecture', slug: 'concepts/architecture' }],
				},
				{
					label: 'Reference',
					items: [
						{ label: 'API reference (rustdoc)', link: '/api/openxml/' },
						{ label: 'Command-line tool', slug: 'reference/cli' },
						{ label: 'Feature coverage', slug: 'reference/coverage' },
						{ label: 'Roadmap', link: `${REPOSITORY}/blob/main/docs/ROADMAP.md` },
					],
				},
			],
		}),
	],
});
