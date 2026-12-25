import { error } from '@sveltejs/kit';
import { PUBLIC_API_URL } from '$app/env/public';
import type { PageServerLoad } from './$types';

export const ssr = true;

export const load: PageServerLoad = async ({ params, locals, cookies, fetch, setHeaders }) => {
	if (!PUBLIC_API_URL || !/^https?:\/\//.test(PUBLIC_API_URL)) {
		return { profile: null };
	}

	const jwtCookie = cookies.get('jwt');
	const headers: Record<string, string> = {};
	if (jwtCookie) {
		headers['Authorization'] = `Bearer ${jwtCookie}`;
	}

	const res = await fetch(
		`${PUBLIC_API_URL}/users/profile/${encodeURIComponent(params.username)}?page=1&limit=12`,
		{ headers }
	);

	if (res.status === 404) {
		error(404, 'Channel not found');
	}
	if (!res.ok) {
		error(res.status, 'Failed to load channel');
	}

	const profile = await res.json();

	setHeaders({
		'Cache-Control':
			locals.user || jwtCookie ? 'private, no-store' : 'public, s-maxage=30, stale-while-revalidate=60'
	});

	return { profile };
};
