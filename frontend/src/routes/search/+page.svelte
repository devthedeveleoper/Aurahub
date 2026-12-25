<script lang="ts">
	import { page } from '$app/state';
	import { fetchApi } from '#lib/postbox';
	import VideoThumbnail from '#lib/components/StampFrame.svelte';
	import WatchLaterButton from '#lib/components/BookmarkPin.svelte';
	import { createQuery, useQueryClient } from '@tanstack/svelte-query';
	import { Skeleton } from '#lib/components/ui/skeleton';
	import { Button } from '#lib/components/ui/button';
	import { getContentMode } from '#lib/gatekeeper.svelte';

	const contentModeState = getContentMode();

	const queryClient = useQueryClient();

	let queryStr = $derived(page.url.searchParams.get('q') || '');

	const searchQuery = createQuery(
		() => ({
			queryKey: ['search', queryStr, contentModeState.isAdult],
			queryFn: async () => {
				if (!queryStr) return { videos: [], total: 0 };
				const res = await fetchApi(`/videos/search?q=${encodeURIComponent(queryStr)}`);
				return {
					videos: res.videos || res.data || [],
					total: res.total || (res.videos || []).length
				};
			}
		}),
		() => queryClient
	);

	function formatTimeAgo(dateString: string) {
		if (!dateString) return '';
		const seconds = Math.floor((Date.now() - new Date(dateString).getTime()) / 1000);
		if (seconds < 60) return 'just now';
		const mins = Math.floor(seconds / 60);
		if (mins < 60) return `${mins}m ago`;
		const hrs = Math.floor(mins / 60);
		if (hrs < 24) return `${hrs}h ago`;
		const days = Math.floor(hrs / 24);
		if (days < 30) return `${days}d ago`;
		const months = Math.floor(days / 30);
		if (months < 12) return `${months}mo ago`;
		return `${Math.floor(months / 12)}y ago`;
	}

	function formatViews(count: number) {
		const n = count || 0;
		if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
		if (n >= 1_000) return `${(n / 1_000).toFixed(1)}K`;
		return `${n}`;
	}

	function formatDuration(seconds: number) {
		if (!seconds) return '';
		const h = Math.floor(seconds / 3600);
		const m = Math.floor((seconds % 3600) / 60);
		const s = Math.floor(seconds % 60);
		if (h > 0) return `${h}:${m.toString().padStart(2, '0')}:${s.toString().padStart(2, '0')}`;
		return `${m}:${s.toString().padStart(2, '0')}`;
	}
</script>

<svelte:head>
	<title>{queryStr ? `${queryStr} - Search` : 'Search'} - Aurahub</title>
</svelte:head>

<div class="max-w-4xl space-y-5 pb-8">
	<div class="border-b border-[var(--border)] pb-3">
		<h1 class="text-xl font-semibold text-[var(--text)]">
			{#if queryStr}
				Results for "{queryStr}"
			{:else}
				Search
			{/if}
		</h1>
		{#if queryStr && searchQuery.data}
			<p class="mt-0.5 text-xs tabular-nums text-[var(--text-2)]">
				{searchQuery.data.videos?.length || 0} matching videos
			</p>
		{/if}
	</div>

	{#if searchQuery.isPending && queryStr}
		<div class="flex flex-col gap-4" aria-busy="true">
			{#each Array(5) as _}
				<div class="flex flex-col gap-3 sm:flex-row">
					<Skeleton class="aspect-video w-full shrink-0 sm:w-64" />
					<div class="flex-1 space-y-2 py-0.5">
						<Skeleton class="h-4 w-3/4" />
						<Skeleton class="h-3 w-1/3" />
						<Skeleton class="h-3 w-1/2" />
					</div>
				</div>
			{/each}
		</div>
	{:else if searchQuery.isError}
		<div class="max-w-lg border-y border-[var(--border)] py-8" role="alert">
			<h2 class="text-base font-semibold text-[var(--danger)]">Search failed</h2>
			<p class="mt-1 text-sm text-[var(--text-2)]">
				{searchQuery.error.message || 'Could not load search results.'}
			</p>
			<Button variant="outline" size="sm" class="mt-3" onclick={() => searchQuery.refetch()}>
				Retry
			</Button>
		</div>
	{:else if !queryStr || searchQuery.data?.videos.length === 0}
		<div class="max-w-lg border-y border-[var(--border)] py-8">
			<h2 class="text-base font-semibold text-[var(--text)]">
				{queryStr ? 'No matching videos' : 'Enter a search query'}
			</h2>
			<p class="mt-1 text-sm text-[var(--text-2)]">
				{queryStr
					? 'Try different keywords or a channel name.'
					: 'Use the search bar above to find videos and channels.'}
			</p>
		</div>
	{:else if searchQuery.data}
		<div class="flex flex-col gap-4">
			{#each searchQuery.data.videos.filter((v: any) => !v.isShort) as video (video.id || video.fileId)}
				{@const uname = video.uploader?.username || video.uploader_username || 'Unknown'}
				<a
					href={`/watch/${video.fileId || video.id}`}
					class="group flex min-w-0 flex-col gap-3 rounded-[6px] sm:flex-row"
				>
					<VideoThumbnail {video} class="aspect-video w-full shrink-0 sm:w-64">
						<WatchLaterButton videoId={video.id} />
						{#if video.duration}
							<span class="absolute right-1.5 bottom-1.5 rounded-[6px] bg-[#121416]/85 px-1.5 py-0.5 text-xs font-medium leading-4 tabular-nums text-[#eceef0]">
								{formatDuration(video.duration)}
							</span>
						{/if}
					</VideoThumbnail>

					<div class="flex min-w-0 flex-1 flex-col gap-1">
						<h2 class="line-clamp-2 text-base font-semibold leading-snug text-[var(--text)] transition-colors duration-150 group-hover:text-[var(--accent)]">
							{video.title}
						</h2>
						<p class="text-xs tabular-nums text-[var(--text-2)]">
							{formatViews(video.views)} views · {formatTimeAgo(video.createdAt || video.created_at)}
						</p>
						<div class="mt-1 flex items-center gap-2 text-xs text-[var(--text-2)]">
							<img
								src={video.uploader?.avatar ||
									video.uploader_avatar ||
									`https://api.dicebear.com/7.x/identicon/svg?seed=${encodeURIComponent(uname)}`}
								alt={uname}
								class="h-5 w-5 rounded-full object-cover"
							/>
							<span class="truncate">{uname}</span>
						</div>
						{#if video.description}
							<p class="mt-1 line-clamp-2 text-xs text-[var(--text-2)]">
								{video.description}
							</p>
						{/if}
					</div>
				</a>
			{/each}
		</div>
	{/if}
</div>
