<script lang="ts">
	import { enhance } from '$app/forms';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { Loader2 } from 'lucide-svelte';
	import { fetchApi, setAuthToken } from '#lib/postbox';
	import { getResident } from '#lib/resident.svelte';
	import { useQueryClient } from '@tanstack/svelte-query';
	import { Button } from '#lib/components/ui/button';
	import { Input } from '#lib/components/ui/input';
	import { Label } from '#lib/components/ui/label';

	let { form } = $props();

	const queryClient = useQueryClient();
	const userState = getResident();

	let isSubmitting = $state(false);
	let justRegistered = $derived(page.url.searchParams.get('registered') === '1');
	let fieldErrors = $derived(
		(form?.fieldErrors ?? {}) as { email?: string; password?: string }
	);
</script>

<svelte:head>
	<title>Sign in - Aurahub</title>
</svelte:head>

<div class="mx-auto mt-8 w-full max-w-sm space-y-6 pb-12 sm:mt-16">
	<div class="space-y-1">
		<h1 class="text-2xl font-semibold tracking-tight text-[var(--text)]">Sign in</h1>
		<p class="text-sm text-[var(--text-2)]">Use your Aurahub account to continue.</p>
	</div>

	{#if justRegistered && !form?.error}
		<div class="rounded-[6px] border border-[var(--border)] bg-[var(--surface)] px-3 py-2 text-xs text-[var(--text)]" role="status">
			Account created. Sign in to continue.
		</div>
	{/if}

	{#if form?.success}
		<div class="rounded-[6px] border border-[var(--border)] bg-[var(--surface)] px-3 py-2 text-xs text-[var(--text)]" role="status">
			Signed in. <a href="/" class="font-medium text-[var(--accent)] hover:underline">Continue to home</a>.
		</div>
	{/if}

	{#if form?.error}
		<div class="rounded-[6px] border border-[var(--danger)]/40 bg-[var(--danger)]/10 px-3 py-2 text-xs text-[var(--danger)]" role="alert">
			{form.error}
		</div>
	{/if}

	<form
		method="POST"
		action="?/login"
		use:enhance={() => {
			isSubmitting = true;
			return async ({ result, update }) => {
				try {
					if (result.type === 'success' && result.data?.success) {
						const payload = result.data as { token?: string | null; user?: any };
						if (payload.token) setAuthToken(payload.token);
						if (payload.user) {
							userState.setUser(payload.user);
						} else {
							try {
								userState.setUser(await fetchApi('/auth/me'));
							} catch {}
						}
						queryClient.clear();
						await goto('/', { invalidateAll: true });
						return;
					}
					await update();
				} finally {
					isSubmitting = false;
				}
			};
		}}
		class="space-y-4"
	>
		<div class="space-y-1.5">
			<Label for="email" class="text-xs font-medium text-[var(--text)]">Email</Label>
			<Input
				id="email"
				name="email"
				type="email"
				value={form?.email ?? ''}
				placeholder="name@example.com"
				autocomplete="email"
				required
				class={fieldErrors.email ? 'border-[var(--danger)]' : ''}
			/>
			{#if fieldErrors.email}
				<p class="text-xs text-[var(--danger)]">{fieldErrors.email}</p>
			{/if}
		</div>

		<div class="space-y-1.5">
			<Label for="password" class="text-xs font-medium text-[var(--text)]">Password</Label>
			<Input
				id="password"
				name="password"
				type="password"
				placeholder="Password"
				autocomplete="current-password"
				required
				class={fieldErrors.password ? 'border-[var(--danger)]' : ''}
			/>
			{#if fieldErrors.password}
				<p class="text-xs text-[var(--danger)]">{fieldErrors.password}</p>
			{/if}
		</div>

		<Button type="submit" disabled={isSubmitting} class="w-full">
			{#if isSubmitting}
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
