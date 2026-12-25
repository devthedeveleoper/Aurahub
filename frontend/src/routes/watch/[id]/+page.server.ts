import { error } from '@sveltejs/kit';
import { PUBLIC_API_URL } from '$app/env/public';
import type { PageServerLoad } from './$types';

export const ssr = true;

export const load: PageServerLoad = async ({ params, locals, cookies, fetch, setHeaders }) => {
	// In local dev without an absolute PUBLIC_API_URL, fall back cleanly to client-side /api fetches.
	if (!PUBLIC_API_URL || !/^https?:\/\//.test(PUBLIC_API_URL)) {
		return {
			video: null,
			comments: null as Promise<any[]> | null,
			suggestions: null as Promise<any> | null
		};
	}

	const jwtCookie = cookies.get('jwt');
	const headers: Record<string, string> = {};
	if (jwtCookie) {
		headers['Authorization'] = `Bearer ${jwtCookie}`;
	}

	const res = await fetch(`${PUBLIC_API_URL}/videos/${encodeURIComponent(params.id)}`, {
		headers
	});

	if (res.status === 404) {
		error(404, 'Video not found');
	}
	if (res.status === 403) {
		error(403, 'This video is restricted');
	}
	if (!res.ok) {
		error(res.status, 'Failed to load video');
	}

	const video = await res.json();

	// Never CDN-cache authenticated, 18+, or non-public video responses.
	const isPrivateOrSensitive =
		!!locals.user || !!jwtCookie || !!video?.isAdult || video?.visibility !== 'public';
	setHeaders({
		'Cache-Control': isPrivateOrSensitive
			? 'private, no-store'
			: 'public, s-maxage=30, stale-while-revalidate=60'
	});

	const resolvedId = video?.id || params.id;

	// Stream non-critical data so the player, title, and OG tags flush immediately.
	const comments: Promise<any[]> = fetch(
		`${PUBLIC_API_URL}/comments/${encodeURIComponent(resolvedId)}`,
		{ headers }
	)
		.then(async (r) => {
			if (!r.ok) return [];
			const json = await r.json();
			return json.comments || json.data || [];
		})
		.catch(() => []);

	const suggestions: Promise<any> = fetch(
		`${PUBLIC_API_URL}/videos/suggestions?exclude=${encodeURIComponent(resolvedId)}&limit=10&page=1`,
		{ headers }
	)
		.then(async (r) => (r.ok ? r.json() : null))
		.catch(() => null);

	return {
		video,
		comments,
		suggestions
	};
};
