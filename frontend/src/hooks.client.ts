import type { HandleClientError } from '@sveltejs/kit/hooks';

export const handleError: HandleClientError = ({ kind, error, event }) => {
	if (kind === 'app' || kind === 'framework') {
		return { status: error.status, message: error.message };
	}

	const errorId = crypto.randomUUID();
	console.error(`[client-error:${errorId}]`, event.url.pathname, error);

	return {
		status: 500,
		message: 'An unexpected error occurred. Please reload and try again.',
		errorId
	};
};
