// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import { offlineIntegrations, offlineSidebar } from './src/offline.mjs';
import { basePath, offline, repoUrl, siteUrl } from './src/site.mjs';

// GitHub Pages of the repository "openxclient": https://<owner>.github.io/openxclient/ (src/site.mjs holds the
// owner and the overrides for a custom domain). OXC_DOCS_OFFLINE=1 builds the offline copy of the docs that
// ships inside the product instead (src/offline.mjs).
export default defineConfig({
	// Offline no site address: no sitemap, no canonical links.
	site: offline ? undefined : siteUrl,
	base: basePath,
	trailingSlash: 'always',
	integrations: [
		...offlineIntegrations,
		starlight({
			title: 'OpenXClient',
			description: 'Open web client for Milestone XProtect 2026: users, roles, permissions, devices, hardware, servers, live view, recordings, system status, work schedules and reports.',
			favicon: '/favicon.svg',
			// No Previous / Next cards under the pages (as on the other sites of the community look).
			pagination: false,
			// Inter, served from this site (@fontsource-variable/inter, no other host), the community look of the MS Community
			// Plugins site (src/community), then OpenXClient's own parts.
			customCss: ['@fontsource-variable/inter', './src/community/community.css', './src/styles/openxclient.css'],
			// Offline: no search (needs WebAssembly, which the product's Content-Security-Policy refuses), no links
			// that need the internet.
			pagefind: !offline,
			social: offline ? [] : [{ icon: 'github', label: 'GitHub', href: repoUrl }],
			...(offline ? {} : { editLink: { baseUrl: `${repoUrl}/edit/main/site/` } }),
			lastUpdated: false,
			components: {
				SiteTitle: './src/components/SiteTitle.astro',
				// Light and dark: Starlight's ThemeProvider sets the stored choice before the first paint; the header's switch
				// (src/community/Header.astro) replaces Starlight's theme select.
				ThemeSelect: './src/community/NoThemeSelect.astro',
				Header: './src/community/Header.astro',
				Hero: './src/community/Hero.astro',
				PageFrame: './src/community/PageFrame.astro',
				Footer: './src/community/Footer.astro',
			},
			// The card a shared link shows: public/og/openxclient.png, 1200 x 630, absolute address. Online only.
			head: offline
				? []
				: [
						{ tag: 'meta', attrs: { property: 'og:image', content: `${siteUrl}${basePath.replace(/\/$/, '')}/og/openxclient.png` } },
						{ tag: 'meta', attrs: { property: 'og:image:width', content: '1200' } },
						{ tag: 'meta', attrs: { property: 'og:image:height', content: '630' } },
						{ tag: 'meta', attrs: { property: 'og:image:alt', content: 'OpenXClient: one front end for Milestone XProtect in the browser' } },
						{ tag: 'meta', attrs: { name: 'twitter:card', content: 'summary_large_image' } },
					],
			sidebar: offlineSidebar([
				{ label: 'Home', link: '/' },
				{ label: 'Docs overview', slug: 'docs' },
				{ label: 'Download', slug: 'download' },
				{
					label: 'Get started',
					items: [
						{ label: 'What OpenXClient is', slug: 'start/introduction' },
						{ label: 'Installation', slug: 'start/installation' },
						{ label: 'Signing in', slug: 'start/signing-in' },
						{ label: 'External identity provider', slug: 'start/external-identity-provider' },
						{ label: 'Install as app', slug: 'start/install-as-app' },
						{ label: 'Smart bar', slug: 'start/smart-bar' },
						{ label: 'Assistant', slug: 'start/assistant' },
					],
				},
				{
					label: 'Viewing',
					collapsed: true,
					items: [
						{ label: 'Viewing mode and views', slug: 'viewing/views' },
						{ label: 'Live', slug: 'viewing/live' },
						{ label: 'Archive', slug: 'viewing/archive' },
						{ label: 'PTZ', slug: 'viewing/ptz' },
						{ label: 'Snapshot and export', slug: 'viewing/export' },
						{ label: 'Alarms', slug: 'viewing/alarms' },
					],
				},
				{
					label: 'System',
					collapsed: true,
					items: [
						{ label: 'Overview and system status', slug: 'guide/overview' },
						{ label: 'Servers', slug: 'guide/servers' },
						{ label: 'Licences', slug: 'guide/licences' },
					],
				},
				{
					label: 'Rules and events',
					collapsed: true,
					items: [
						{ label: 'Rules and events', slug: 'guide/rules-events' },
						{ label: 'XVideo-Wall', slug: 'guide/video-wall' },
					],
				},
				{
					label: 'Devices',
					collapsed: true,
					items: [
						{ label: 'Devices and device groups', slug: 'guide/devices' },
						{ label: 'Hardware', slug: 'guide/hardware' },
						{ label: 'Camera settings', slug: 'guide/camera-settings' },
						{ label: 'Live pictures in Configuration', slug: 'guide/live-view' },
					],
				},
				{
					label: 'Users and permissions',
					collapsed: true,
					items: [
						{ label: 'Roles and permissions', slug: 'guide/roles' },
						{ label: 'Users', slug: 'guide/users' },
						{ label: 'User groups', slug: 'guide/user-groups' },
						{ label: 'Work schedules', slug: 'guide/work-schedules' },
					],
				},
				{
					label: 'Reports and logs',
					collapsed: true,
					items: [
						{ label: 'Reports', slug: 'guide/reports' },
						{ label: 'Activity, log and server report', slug: 'guide/activity-log' },
						{ label: 'Milestone logs', slug: 'guide/milestone-logs' },
					],
				},
				{
					label: 'Help',
					collapsed: true,
					items: [
						{ label: 'Troubleshooting', slug: 'help/troubleshooting' },
						{ label: 'Security', slug: 'help/security' },
						{ label: 'Limits and settings', slug: 'help/limits' },
						{ label: 'FAQ', slug: 'help/faq' },
					],
				},
				{
					label: 'Project',
					collapsed: true,
					items: [
						{ label: 'Feature completeness', slug: 'project/feature-status' },
						{ label: 'Changelog', slug: 'project/changelog' },
						{ label: 'Licence and trademarks', slug: 'project/license' },
					],
				},
			]),
		}),
	],
});
