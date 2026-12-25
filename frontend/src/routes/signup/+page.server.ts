import { fail, redirect } from '@sveltejs/kit';
import { PUBLIC_API_URL } from '$app/env/public';
import { z } from 'zod';
import type { Actions } from './$types';

export const ssr = true;

const signupSchema = z.object({
	username: z
		.string()
		.min(3, 'Username must be at least 3 characters.')
		.max(20, 'Username must be 20 characters or fewer.'),
	email: z.string().email('Enter a valid email address.'),
	password: z.string().min(6, 'Password must be at least 6 characters.')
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
	default: async ({ request, fetch }) => {
		const formData = await request.formData();
		const username = String(formData.get('username') ?? '').trim();
		const email = String(formData.get('email') ?? '').trim();
		const password = String(formData.get('password') ?? '');

		const parsed = signupSchema.safeParse({ username, email, password });
		if (!parsed.success) {
			const fieldErrors: { username?: string; email?: string; password?: string } = {};
			for (const issue of parsed.error.issues) {
				const key = issue.path[0];
				if (key === 'username' || key === 'email' || key === 'password') {
					fieldErrors[key] = issue.message;
				}
			}
			return fail(400, { error: '', fieldErrors, username, email });
		}

		const apiBase = resolveApiBase();
		if (!apiBase) {
			return fail(503, {
				error: 'API endpoint is not configured.',
				fieldErrors: {},
				username,
				email
			});
		}

		const res = await fetch(`${apiBase}/auth/register`, {
			method: 'POST',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify(parsed.data)
		});

		if (!res.ok) {
			const errData = await res.json().catch(() => ({}));
			return fail(res.status, {
				error: errData.message || errData.error || 'Sign up failed. Try again.',
				fieldErrors: {},
				username,
				email
			});
		}

		redirect(303, '/login?registered=1');
	}
};
