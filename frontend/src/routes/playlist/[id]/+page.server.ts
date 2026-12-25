import { error } from '@sveltejs/kit';
import { PUBLIC_API_URL } from '$app/env/public';
import type { PageServerLoad } from './$types';

export const ssr = true;

export const load: PageServerLoad = async ({ params, locals, cookies, fetch, setHeaders }) => {
	if (!PUBLIC_API_URL || !/^https?:\/\//.test(PUBLIC_API_URL)) {
		return { playlist: null };
	}

	const jwtCookie = cookies.get('jwt');
	const headers: Record<string, string> = {};
	if (jwtCookie) {
		headers['Authorization'] = `Bearer ${jwtCookie}`;
	}

	const res = await fetch(`${PUBLIC_API_URL}/playlists/${encodeURIComponent(params.id)}`, {
		headers
	});

	if (res.status === 404) {
		error(404, 'Playlist not found');
	}
	if (res.status === 403) {
		error(403, 'This playlist is private');
	}
	if (!res.ok) {
		error(res.status, 'Failed to load playlist');
	}

	const json = await res.json();
	const playlist = json.playlist || json;
	if (json.videos) playlist.videos = json.videos;

	const isPrivate = !!locals.user || !!jwtCookie || playlist?.isPublic === false;
	setHeaders({
		'Cache-Control': isPrivate
			? 'private, no-store'
			: 'public, s-maxage=30, stale-while-revalidate=60'
	});

	return { playlist };
};
