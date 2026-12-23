<script lang="ts">
	import { Loader2 } from 'lucide-svelte';
	import { fetchApi, setAuthToken } from '#lib/api';
	import { createMutation } from '@tanstack/svelte-query';
	import { z } from 'zod';
	import { Button } from '#lib/components/ui/button';
	import { Input } from '#lib/components/ui/input';
	import { Label } from '#lib/components/ui/label';

	const loginSchema = z.object({
		email: z.string().email('Enter a valid email address.'),
		password: z.string().min(1, 'Password is required.')
	});

	let email = $state('');
	let password = $state('');
	let validationErrors = $state<{ email?: string; password?: string }>({});

	const loginMutation = createMutation(() => ({
		mutationFn: async (data: z.infer<typeof loginSchema>) => {
			return await fetchApi('/auth/login', {
				method: 'POST',
				body: JSON.stringify(data)
			});
		},
		onSuccess: (data: any) => {
			if (data?.token) setAuthToken(data.token);
			window.location.href = '/';
		}
	}));

	function handleLogin(e: Event) {
		e.preventDefault();
		validationErrors = {};

		const result = loginSchema.safeParse({ email, password });
		if (!result.success) {
			const errors: Record<string, string> = {};
			const issues = (result.error as any).issues || (result.error as any).errors || [];
			for (const err of issues) {
				if (err.path && err.path[0]) errors[err.path[0].toString()] = err.message;
			}
			validationErrors = errors;
			return;
		}

		loginMutation.mutate(result.data);
	}
</script>

<svelte:head>
	<title>Sign in - Aurahub</title>
</svelte:head>

<div class="mx-auto mt-8 w-full max-w-sm space-y-6 pb-12 sm:mt-16">
	<div class="space-y-1">
		<h1 class="text-2xl font-semibold tracking-tight text-[var(--text)]">Sign in</h1>
		<p class="text-sm text-[var(--text-2)]">Use your Aurahub account to continue.</p>
	</div>

	{#if loginMutation.isError}
		<div class="rounded-[6px] border border-[var(--danger)]/40 bg-[var(--danger)]/10 px-3 py-2 text-xs text-[var(--danger)]" role="alert">
			{loginMutation.error.message || 'Sign in failed. Check your email and password.'}
		</div>
	{/if}

	<form onsubmit={handleLogin} class="space-y-4">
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
				placeholder="Password"
				autocomplete="current-password"
				class={validationErrors.password ? 'border-[var(--danger)]' : ''}
			/>
			{#if validationErrors.password}
				<p class="text-xs text-[var(--danger)]">{validationErrors.password}</p>
			{/if}
		</div>

		<Button type="submit" disabled={loginMutation.isPending} class="w-full">
			{#if loginMutation.isPending}
				<Loader2 class="h-4 w-4 animate-spin" />
				Signing in
			{:else}
				Sign in
			{/if}
		</Button>
	</form>

	<p class="border-t border-[var(--border)] pt-4 text-xs text-[var(--text-2)]">
		No account?
		<a href="/signup" class="font-medium text-[var(--accent)] hover:underline">Create one</a>
	</p>
</div>
