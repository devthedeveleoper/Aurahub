import type { Handle, HandleServerError } from '@sveltejs/kit/hooks';
import { PUBLIC_API_URL } from '$app/env/public';
import type { User } from '#lib/types';

const SECURITY_HEADERS: Record<string, string> = {
	'X-Content-Type-Options': 'nosniff',
	'Referrer-Policy': 'strict-origin-when-cross-origin',
	'Permissions-Policy': 'camera=(), microphone=(), geolocation=()'
};

export const handle: Handle = async ({ event, resolve }) => {
	event.locals.user = null;

	// Resolve authenticated user on SSR when a JWT cookie is present and API origin is configured.
	const jwtCookie = event.cookies.get('jwt');
	if (jwtCookie && PUBLIC_API_URL && /^https?:\/\//.test(PUBLIC_API_URL)) {
		try {
			const res = await event.fetch(`${PUBLIC_API_URL}/auth/me`, {
				headers: {
					Authorization: `Bearer ${jwtCookie}`
				}
			});
			if (res.ok) {
				event.locals.user = (await res.json()) as User;
			}
		} catch (err) {
			console.error('[hooks.server] Failed to resolve session:', err);
		}
	}

	const response = await resolve(event);
	for (const [header, value] of Object.entries(SECURITY_HEADERS)) {
		if (!response.headers.has(header)) {
			response.headers.set(header, value);
		}
	}
	return response;
};

export const handleError: HandleServerError = ({ kind, error, event }) => {
	if (kind === 'app' || kind === 'framework') {
		return { status: error.status, message: error.message };
	}

	const errorId = crypto.randomUUID();
	console.error(`[server-error:${errorId}] ${event.request.method} ${event.url.pathname}`, error);

	return {
		status: 500,
		message: 'Something went wrong on our end. Please try again.',
		errorId
	};
};
