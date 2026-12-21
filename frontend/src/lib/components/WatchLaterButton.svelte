<script lang="ts">
	import { fetchApi } from '#lib/api';
	import { userState } from '#lib/user.svelte';
	import { Clock, Check } from 'lucide-svelte';

	let { videoId } = $props();
	let isSaved = $state(false);

	async function toggleWatchLater(e: Event) {
		e.preventDefault();
		e.stopPropagation();

		if (!userState.user) {
			window.location.href = '/login';
			return;
		}

		try {
			const action = isSaved ? 'remove' : 'add';
			await fetchApi('/user/watch-later', {
				method: 'POST',
				body: JSON.stringify({ videoId, action })
			});
			isSaved = !isSaved;
		} catch (err) {
			console.error('Failed to toggle watch later', err);
		}
	}
</script>

{#if userState.user}
	<button
		type="button"
		onclick={toggleWatchLater}
		title={isSaved ? 'Remove from watch later' : 'Save to watch later'}
		aria-label={isSaved ? 'Remove from watch later' : 'Save to watch later'}
		class="absolute top-1.5 right-1.5 z-20 flex h-7 w-7 cursor-pointer items-center justify-center rounded-[6px] bg-[#121416]/85 text-[#eceef0] opacity-0 transition-opacity duration-150 group-hover:opacity-100 focus-visible:opacity-100 hover:bg-[#121416]"
	>
		{#if isSaved}
			<Check class="h-3.5 w-3.5 text-[#7c9dff]" />
		{:else}
			<Clock class="h-3.5 w-3.5" />
		{/if}
	</button>
{/if}
