import { Style, Avatar } from '@dicebear/core';
import initialFace from '@dicebear/styles/initial-face.json' with { type: 'json' };

const style = new Style(initialFace);
const cache = new Map<string, string>();
const MAX_CACHE = 200;

export function getDefaultAvatar(seed?: string | null): string {
	const key = (seed || 'aurahub').trim() || 'aurahub';
	const cached = cache.get(key);
	if (cached) return cached;

	const dataUri = new Avatar(style, {
		seed: key,
		size: 128
	}).toDataUri();

	if (cache.size >= MAX_CACHE) {
		const oldest = cache.keys().next().value;
		if (oldest !== undefined) cache.delete(oldest);
	}
	cache.set(key, dataUri);
	return dataUri;
}

export function resolveAvatar(url?: string | null, seed?: string | null): string {
	const trimmed = url?.trim();
	// Treat empty values and the backend's generated identicon path as "no uploaded avatar".
	if (!trimmed || trimmed.startsWith('/api/avatar/')) {
		return getDefaultAvatar(seed);
	}
	return trimmed;
}
