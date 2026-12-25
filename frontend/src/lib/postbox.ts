import { PUBLIC_API_URL } from '$app/env/public';
import { isAdultModeBrowser } from '#lib/gatekeeper.svelte';

export const API_URL = PUBLIC_API_URL || '/api';
const TOKEN_KEY = 'aurahub_token';

export function getAuthToken(): string | null {
	if (typeof localStorage === 'undefined') return null;
	try {
		return localStorage.getItem(TOKEN_KEY);
	} catch {
		return null;
	}
}

export function setAuthToken(token: string | null) {
	if (typeof localStorage === 'undefined') return;
	try {
		if (token) localStorage.setItem(TOKEN_KEY, token);
		else localStorage.removeItem(TOKEN_KEY);
	} catch {}
}

export async function fetchApi<T = any>(endpoint: string, options: RequestInit = {}): Promise<T> {
	const isFormData = options.body instanceof FormData;
	const headers: Record<string, string> = { ...(options.headers as Record<string, string>) };

	if (!isFormData) {
		headers['Content-Type'] = 'application/json';
	}

	const token = getAuthToken();
	if (token && !headers['Authorization']) {
		headers['Authorization'] = `Bearer ${token}`;
	}

	let finalEndpoint = endpoint;
	if (isAdultModeBrowser() && !finalEndpoint.includes('adult=')) {
		const separator = finalEndpoint.includes('?') ? '&' : '?';
		finalEndpoint += `${separator}adult=true`;
	}

	const res = await fetch(`${API_URL}${finalEndpoint}`, {
		...options,
		headers,
		credentials: 'include'
	});

	if (!res.ok) {
		const errorData = await res.json().catch(() => ({ message: 'API Request failed' }));
		throw new Error(errorData.message || errorData.error || `API Error: ${res.status}`);
	}

	return res.json() as Promise<T>;
}
