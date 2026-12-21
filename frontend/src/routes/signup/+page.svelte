<script lang="ts">
	import { Loader2 } from 'lucide-svelte';
	import { fetchApi } from '#lib/api';
	import { createMutation } from '@tanstack/svelte-query';
	import { z } from 'zod';
	import { Button } from '#lib/components/ui/button';
	import { Input } from '#lib/components/ui/input';
	import { Label } from '#lib/components/ui/label';

	const signupSchema = z.object({
		username: z
			.string()
			.min(3, 'Username must be at least 3 characters.')
			.max(20, 'Username must be 20 characters or fewer.'),
		email: z.string().email('Enter a valid email address.'),
		password: z.string().min(6, 'Password must be at least 6 characters.')
	});

	let username = $state('');
	let email = $state('');
	let password = $state('');
	let validationErrors = $state<{ username?: string; email?: string; password?: string }>({});

	const signupMutation = createMutation(() => ({
		mutationFn: async (data: z.infer<typeof signupSchema>) => {
			return await fetchApi('/auth/register', {
				method: 'POST',
				body: JSON.stringify(data)
			});
		},
		onSuccess: () => {
			window.location.href = '/login';
		}
	}));

	function handleSignup(e: Event) {
		e.preventDefault();
		validationErrors = {};

		const result = signupSchema.safeParse({ username, email, password });
		if (!result.success) {
			const errors: Record<string, string> = {};
			const issues = (result.error as any).issues || (result.error as any).errors || [];
			for (const err of issues) {
				if (err.path && err.path[0]) errors[err.path[0].toString()] = err.message;
			}
			validationErrors = errors;
			return;
		}

		signupMutation.mutate(result.data);
	}
</script>

<svelte:head>
	<title>Sign up - Aurahub</title>
</svelte:head>

<div class="mx-auto mt-8 w-full max-w-sm space-y-6 pb-12 sm:mt-16">
	<div class="space-y-1">
		<h1 class="text-2xl font-semibold tracking-tight text-[var(--text)]">Create account</h1>
		<p class="text-sm text-[var(--text-2)]">Register to upload videos, subscribe, and comment.</p>
	</div>

	{#if signupMutation.isError}
		<div class="rounded-[6px] border border-[var(--danger)]/40 bg-[var(--danger)]/10 px-3 py-2 text-xs text-[var(--danger)]" role="alert">
			{signupMutation.error.message || 'Sign up failed. Try again.'}
		</div>
	{/if}

	<form onsubmit={handleSignup} class="space-y-4">
		<div class="space-y-1.5">
			<Label for="username" class="text-xs font-medium text-[var(--text)]">Username</Label>
			<Input
				id="username"
				type="text"
				bind:value={username}
				placeholder="username"
				autocomplete="username"
				class={validationErrors.username ? 'border-[var(--danger)]' : ''}
			/>
			{#if validationErrors.username}
				<p class="text-xs text-[var(--danger)]">{validationErrors.username}</p>
			{/if}
		</div>

		<div class="space-y-1.5">
			<Label for="email" class="text-xs font-medium text-[var(--text)]">Email</Label>
			<Input
				id="email"
				type="email"
				bind:value={email}
				placeholder="name@example.com"
				autocomplete="email"
				class={validationErrors.email ? 'border-[var(--danger)]' : ''}
			/>
			{#if validationErrors.email}
				<p class="text-xs text-[var(--danger)]">{validationErrors.email}</p>
			{/if}
		</div>

		<div class="space-y-1.5">
			<Label for="password" class="text-xs font-medium text-[var(--text)]">Password</Label>
			<Input
				id="password"
				type="password"
				bind:value={password}
				placeholder="At least 6 characters"
				autocomplete="new-password"
				class={validationErrors.password ? 'border-[var(--danger)]' : ''}
			/>
			{#if validationErrors.password}
				<p class="text-xs text-[var(--danger)]">{validationErrors.password}</p>
			{/if}
		</div>

		<Button type="submit" disabled={signupMutation.isPending} class="w-full">
			{#if signupMutation.isPending}
				<Loader2 class="h-4 w-4 animate-spin" />
				Creating account
			{:else}
				Create account
			{/if}
		</Button>
	</form>

	<p class="border-t border-[var(--border)] pt-4 text-xs text-[var(--text-2)]">
		Already have an account?
		<a href="/login" class="font-medium text-[var(--accent)] hover:underline">Sign in</a>
	</p>
</div>
