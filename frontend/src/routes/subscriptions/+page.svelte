<script lang="ts">
	import { fetchApi } from '#lib/postbox';
	import { infiniteScroll } from '#lib/actions';
	import VideoThumbnail from '#lib/components/StampFrame.svelte';
	import WatchLaterButton from '#lib/components/BookmarkPin.svelte';
	import { Loader2 } from 'lucide-svelte';
	import { createInfiniteQuery, useQueryClient } from '@tanstack/svelte-query';
	import { Skeleton } from '#lib/components/ui/skeleton';
	import { Button } from '#lib/components/ui/button';

	const queryClient = useQueryClient();
	const limit = 16;

	const subscriptionsQuery = createInfiniteQuery(
		() => ({
			queryKey: ['subscriptions', limit],
			queryFn: async ({ pageParam = 1 }) =>
				await fetchApi(`/videos/feed/subscriptions?page=${pageParam}&limit=${limit}`),
			getNextPageParam: (lastPage: any) =>
				lastPage.currentPage < lastPage.totalPages ? lastPage.currentPage + 1 : undefined,
			initialPageParam: 1
		}),
		() => queryClient
	);

	let subscriptionVideos = $derived.by(() => {
		const seen = new Set<string>();
		const list: any[] = [];
		for (const p of subscriptionsQuery.data?.pages || []) {
			for (const v of p?.videos || []) {
				if (v.isShort) continue;
				const key = String(v.id || v.fileId);
				if (!key || seen.has(key)) continue;
				seen.add(key);
				list.push(v);
			}
		}
		return list;
	});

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
</script>

<svelte:head>
	<title>Subscriptions - Aurahub</title>
</svelte:head>

<div class="space-y-4 pb-8">
	<div class="border-b border-[var(--border)] pb-3">
		<h1 class="text-xl font-semibold text-[var(--text)]">Subscriptions</h1>
		<p class="mt-0.5 text-xs text-[var(--text-2)]">Latest uploads from channels you follow</p>
	</div>

	{#if subscriptionsQuery.isPending}
		<div class="grid grid-cols-1 gap-x-4 gap-y-6 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4" aria-busy="true">
			{#each Array(8) as _}
				<div class="flex flex-col gap-2">
					<Skeleton class="aspect-video w-full" />
					<div class="flex items-start gap-2.5">
						<Skeleton class="h-8 w-8 shrink-0 rounded-full" />
						<div class="flex-1 space-y-1.5">
							<Skeleton class="h-3.5 w-11/12" />
							<Skeleton class="h-3 w-1/2" />
						</div>
					</div>
				</div>
			{/each}
		</div>
	{:else if subscriptionsQuery.isError}
		<div class="max-w-lg border-y border-[var(--border)] py-8" role="alert">
			<h2 class="text-base font-semibold text-[var(--danger)]">Could not load subscriptions</h2>
			<p class="mt-1 text-sm text-[var(--text-2)]">{subscriptionsQuery.error.message}</p>
			<Button variant="outline" size="sm" class="mt-3" onclick={() => subscriptionsQuery.refetch()}>
				Retry
			</Button>
		</div>
	{:else if subscriptionVideos.length === 0}
		<div class="max-w-lg border-y border-[var(--border)] py-8">
			<h2 class="text-base font-semibold text-[var(--text)]">No recent uploads</h2>
			<p class="mt-1 text-sm text-[var(--text-2)]">
				Channels you subscribe to have not uploaded recently.
			</p>
			<Button size="sm" class="mt-3" href="/">Browse home</Button>
		</div>
	{:else}
		<div class="grid grid-cols-1 gap-x-4 gap-y-6 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
			{#each subscriptionVideos as video (video.id || video.fileId)}
				{@const uname = video.uploader?.username || video.uploader_username || 'Unknown'}
				{@const avatar = video.uploader?.avatar || video.uploader_avatar || `https://api.dicebear.com/7.x/identicon/svg?seed=${encodeURIComponent(uname)}`}
				<a href={`/watch/${video.fileId || video.id}`} class="group flex min-w-0 flex-col gap-2 rounded-[6px]">
					<VideoThumbnail {video} class="aspect-video w-full">
						<WatchLaterButton videoId={video.id} />
					</VideoThumbnail>
					<div class="flex min-w-0 items-start gap-2.5">
						<img
							src={avatar}
							alt={uname}
							loading="lazy"
							class="mt-0.5 h-8 w-8 shrink-0 rounded-full border border-[var(--border)] object-cover"
						/>
						<div class="flex min-w-0 flex-1 flex-col gap-0.5">
							<h3
								class="line-clamp-2 text-sm font-semibold leading-snug text-[var(--text)] transition-colors duration-150 group-hover:text-[var(--accent)]"
								title={video.title}
							>
								{video.title}
							</h3>
							<p class="truncate text-xs text-[var(--text-2)]">{uname}</p>
							<p class="text-xs tabular-nums text-[var(--text-2)]">
								{formatViews(video.views)} views · {formatTimeAgo(video.createdAt || video.created_at)}
							</p>
						</div>
					</div>
				</a>
			{/each}
		</div>

		{#if subscriptionsQuery.hasNextPage}
			<div
				use:infiniteScroll={() => {
					if (subscriptionsQuery.hasNextPage && !subscriptionsQuery.isFetchingNextPage) {
						subscriptionsQuery.fetchNextPage();
					}
				}}
				class="mt-6 flex items-center justify-center py-4 text-xs text-[var(--text-2)]"
			>
				{#if subscriptionsQuery.isFetchingNextPage}
					<span class="inline-flex items-center gap-2">
						<Loader2 class="h-4 w-4 animate-spin" />
						Loading more videos
					</span>
				{/if}
			</div>
		{:else if subscriptionVideos.length > 0}
			<p class="mt-6 border-t border-[var(--border)] pt-4 text-center text-xs text-[var(--text-2)]">
				You're all caught up.
			</p>
		{/if}
	{/if}
</div>
