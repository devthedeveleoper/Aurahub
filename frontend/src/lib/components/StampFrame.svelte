<script lang="ts">
	import { getFallbackThumbnailUrl } from '#lib/postcards';
	import { fetchApi } from '#lib/postbox';

	let {
		video,
		class: className = '',
		imgClass = '',
		children = undefined
	}: {
		video: any;
		class?: string;
		imgClass?: string;
		children?: import('svelte').Snippet;
	} = $props();

	let fallbackUrl = $derived(
		getFallbackThumbnailUrl(video.fileId || video.id, video.title, video.category)
	);
	let fetchedUrl = $state('');
	let isFetching = $state(false);
	let useFallback = $state(false);

	let imageUrl = $derived(useFallback ? fallbackUrl : video.thumbnailUrl || fetchedUrl || fallbackUrl);

	$effect(() => {
		const videoId = video.id || video.fileId;
		useFallback = false;
		if (video.thumbnailUrl || !videoId) {
			fetchedUrl = '';
			isFetching = false;
			return;
		}

		let isActive = true;
		isFetching = true;
		fetchedUrl = '';

		fetchApi(`/videos/${videoId}/thumbnail`)
			.then((res) => {
				if (isActive && res && res.thumbnailUrl) {
					fetchedUrl = res.thumbnailUrl;
				}
			})
			.catch(() => {})
			.finally(() => {
				if (isActive) isFetching = false;
			});

		return () => {
			isActive = false;
		};
	});
</script>

<div class="relative overflow-hidden rounded-[6px] bg-[var(--surface)] {className}">
	{#if isFetching}
		<div class="h-full w-full bg-[var(--skeleton)]"></div>
	{:else}
		<img
			src={imageUrl}
			alt={video.title || ''}
			loading="lazy"
			onerror={() => {
				if (!useFallback && imageUrl !== fallbackUrl) {
					useFallback = true;
				}
			}}
			class="h-full w-full object-cover {imgClass}"
		/>
	{/if}

	{@render children?.()}
</div>
