<script lang="ts">
	import { enhance } from '$app/forms';
	import { Loader2 } from 'lucide-svelte';
	import { Button } from '#lib/components/ui/button';
	import { Input } from '#lib/components/ui/input';
	import { Label } from '#lib/components/ui/label';

	let { form } = $props();

	let isSubmitting = $state(false);
	let fieldErrors = $derived(
		(form?.fieldErrors ?? {}) as { username?: string; email?: string; password?: string }
	);
</script>

<svelte:head>
	<title>Sign up - Aurahub</title>
</svelte:head>

<div class="mx-auto mt-8 w-full max-w-sm space-y-6 pb-12 sm:mt-16">
	<div class="space-y-1">
		<h1 class="text-2xl font-semibold tracking-tight text-[var(--text)]">Create account</h1>
		<p class="text-sm text-[var(--text-2)]">Register to upload videos, subscribe, and comment.</p>
	</div>

	{#if form?.error}
		<div class="rounded-[6px] border border-[var(--danger)]/40 bg-[var(--danger)]/10 px-3 py-2 text-xs text-[var(--danger)]" role="alert">
			{form.error}
		</div>
	{/if}

	<form
		method="POST"
		use:enhance={() => {
			isSubmitting = true;
			return async ({ update }) => {
				try {
					await update();
				} finally {
					isSubmitting = false;
				}
			};
		}}
		class="space-y-4"
	>
		<div class="space-y-1.5">
			<Label for="username" class="text-xs font-medium text-[var(--text)]">Username</Label>
			<Input
				id="username"
				name="username"
				type="text"
				value={form?.username ?? ''}
				placeholder="username"
				autocomplete="username"
				required
				class={fieldErrors.username ? 'border-[var(--danger)]' : ''}
			/>
			{#if fieldErrors.username}
				<p class="text-xs text-[var(--danger)]">{fieldErrors.username}</p>
			{/if}
		</div>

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
				placeholder="At least 6 characters"
				autocomplete="new-password"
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
