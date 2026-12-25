import { fail } from '@sveltejs/kit';
import { PUBLIC_API_URL } from '$app/env/public';
import { z } from 'zod';
import type { Actions } from './$types';

export const ssr = true;

const loginSchema = z.object({
	email: z.string().email('Enter a valid email address.'),
	password: z.string().min(1, 'Password is required.')
});

function resolveApiBase(): string {
	if (PUBLIC_API_URL && /^https?:\/\//.test(PUBLIC_API_URL)) {
		return PUBLIC_API_URL;
	}
	if (import.meta.env.DEV) {
		return 'http://localhost:8080/api';
	}
	return '';
}

export const actions: Actions = {
	login: async ({ request, cookies, fetch, url }) => {
		const formData = await request.formData();
		const email = String(formData.get('email') ?? '').trim();
		const password = String(formData.get('password') ?? '');

		const parsed = loginSchema.safeParse({ email, password });
		if (!parsed.success) {
			const fieldErrors: { email?: string; password?: string } = {};
			for (const issue of parsed.error.issues) {
				const key = issue.path[0];
				if (key === 'email' || key === 'password') fieldErrors[key] = issue.message;
			}
			return fail(400, { error: '', fieldErrors, email });
		}

		const apiBase = resolveApiBase();
		if (!apiBase) {
			return fail(503, {
				error: 'API endpoint is not configured.',
				fieldErrors: {},
				email
			});
		}

		const res = await fetch(`${apiBase}/auth/login`, {
			method: 'POST',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify(parsed.data)
		});

		if (!res.ok) {
			const errData = await res.json().catch(() => ({}));
			return fail(res.status, {
				error: errData.message || errData.error || 'Sign in failed. Check your email and password.',
				fieldErrors: {},
				email
			});
		}

		const data = await res.json();
		if (data?.token) {
			cookies.set('jwt', data.token, {
				path: '/',
				httpOnly: true,
				secure: url.protocol === 'https:',
				sameSite: 'lax',
				maxAge: 60 * 60 * 24 * 7
			});
		}

		return {
			success: true,
			user: data?.user ?? null,
			token: data?.token ?? null
		};
	},

	logout: async ({ cookies }) => {
		cookies.delete('jwt', { path: '/' });
		return { loggedOut: true };
	}
};
