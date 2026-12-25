<script lang="ts">
	import { page } from '$app/state';
	import { Button } from '#lib/components/ui/button';
</script>

<svelte:head>
	<title>{page.status} - Aurahub</title>
</svelte:head>

<div class="mx-auto flex max-w-lg flex-col items-start gap-3 border-y border-[var(--border)] py-12">
	<span class="rounded-[6px] border border-[var(--border)] bg-[var(--surface)] px-2 py-0.5 text-xs font-medium tabular-nums text-[var(--text-2)]">
		Error {page.status}
	</span>
	<h1 class="text-xl font-semibold tracking-tight text-[var(--text)]">
		{#if page.status === 404}
			Page not found
		{:else if page.status >= 500}
			Something went wrong
		{:else}
			Unable to load page
		{/if}
	</h1>
	<p class="text-sm text-[var(--text-2)]">
		{page.error?.message ||
			(page.status === 404
				? 'The page you are looking for does not exist or has been moved.'
				: 'An unexpected error occurred. Try again or return home.')}
	</p>
	<div class="mt-2 flex flex-wrap gap-2">
		<Button size="sm" href="/">Back to home</Button>
		<Button variant="outline" size="sm" onclick={() => window.location.reload()}>
			Reload page
		</Button>
	</div>
</div>
