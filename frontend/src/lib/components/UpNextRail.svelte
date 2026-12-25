<script lang="ts">
	import { Play, Loader2, RotateCw } from 'lucide-svelte';
	import VideoThumbnail from '#lib/components/StampFrame.svelte';
	import WatchLaterButton from '#lib/components/BookmarkPin.svelte';
	import { Skeleton } from '#lib/components/ui/skeleton';
	import { Button } from '#lib/components/ui/button';
	import { fetchApi } from '#lib/postbox';
	import { resolveAvatar } from '#lib/avatar';
	import { getContentMode } from '#lib/gatekeeper.svelte';
	import { createQuery, createInfiniteQuery, useQueryClient } from '@tanstack/svelte-query';

	const contentModeState = getContentMode();

	let {
		videoId = '',
		playlistId = null,
		streamedSuggestions = null
	}: {
		videoId?: string;
		playlistId?: string | null;
		streamedSuggestions?: Promise<any> | null;
	} = $props();

	const queryClient = useQueryClient();
	let consumedStreamedKey = '';

	function generateSeed(): string {
		return Math.random().toString(36).substring(2, 10);
	}

	let sidebarSeed = $state<string>(generateSeed());

	function refreshSuggestions() {
		sidebarSeed = generateSeed();
		queryClient.invalidateQueries({ queryKey: ['suggestions', videoId] });
	}

	const playlistQuery = createQuery(
		() => ({
			queryKey: ['playlist', playlistId],
			queryFn: async () => {
				const res = await fetchApi(`/playlists/${playlistId}`);
				const p = res.playlist || res;
				if (res.videos) p.videos = res.videos;
				return p;
			},
			enabled: !!playlistId
		}),
		() => queryClient
	);

	const suggestionsQuery = createInfiniteQuery(
		() => ({
			queryKey: ['suggestions', videoId, contentModeState.isAdult, sidebarSeed],
			queryFn: async ({ pageParam = 1 }) => {
				if (
					pageParam === 1 &&
					streamedSuggestions &&
					!contentModeState.isAdult &&
					consumedStreamedKey !== videoId
				) {
					consumedStreamedKey = videoId;
					const streamed = await streamedSuggestions;
					if (streamed) return streamed;
				}
				return await fetchApi(
					`/videos/suggestions?exclude=${videoId}&limit=10&page=${pageParam}&seed=${sidebarSeed}`
				);
			},
			getNextPageParam: (lastPage: any) => {
				return lastPage.currentPage < lastPage.totalPages ? lastPage.currentPage + 1 : undefined;
			},
			initialPageParam: 1
		}),
		() => queryClient
	);

	function infiniteScroll(node: HTMLElement) {
		const observer = new IntersectionObserver(
			(entries) => {
				if (
					entries[0].isIntersecting &&
					suggestionsQuery.hasNextPage &&
					!suggestionsQuery.isFetchingNextPage
				) {
					suggestionsQuery.fetchNextPage();
				}
			},
			{ rootMargin: '200px' }
		);
		observer.observe(node);
		return {
			destroy() {
				observer.disconnect();
			}
		};
	}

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

	let suggestionVideos = $derived.by(() => {
		const seen = new Set<string>();
		const list: any[] = [];
		for (const p of suggestionsQuery.data?.pages || []) {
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

	function formatDuration(seconds: number) {
		if (!seconds) return '';
		const h = Math.floor(seconds / 3600);
		const m = Math.floor((seconds % 3600) / 60);
		const s = Math.floor(seconds % 60);
		if (h > 0) return `${h}:${m.toString().padStart(2, '0')}:${s.toString().padStart(2, '0')}`;
		return `${m}:${s.toString().padStart(2, '0')}`;
	}
</script>

<section aria-label="Up next" class="flex min-w-0 flex-col gap-4 border-t border-[var(--border)] pt-5">
	{#if playlistQuery.isPending && playlistId}
		<Skeleton class="h-56 w-full" />
	{:else if playlistQuery.data && playlistQuery.data.videos}
		<div class="flex max-h-[420px] min-w-0 flex-col overflow-hidden rounded-[6px] border border-[var(--border)] bg-[var(--bg)]">
			<div class="border-b border-[var(--border)] bg-[var(--surface)] px-3 py-2.5">
				<h2 class="truncate text-sm font-semibold text-[var(--text)]">{playlistQuery.data.title}</h2>
				<p class="text-xs tabular-nums text-[var(--text-2)]">
					{playlistQuery.data.owner?.username || 'Playlist'} · {playlistQuery.data.videos.findIndex(
						(v: any) => v.fileId === videoId || v.id === videoId
					) + 1}/{playlistQuery.data.videos.length}
				</p>
			</div>
			<div class="flex-1 overflow-y-auto divide-y divide-[var(--border)]">
				{#each playlistQuery.data.videos as pv, i}
					{@const active = pv.fileId === videoId || pv.id === videoId}
					<a
						href={`/watch/${pv.fileId || pv.id}?list=${playlistId}`}
						class="flex min-w-0 items-center gap-2.5 px-2.5 py-2 transition-colors duration-150 hover:bg-[var(--surface)] {active ? 'bg-[var(--surface)]' : ''}"
					>
						<div class="flex w-4 shrink-0 items-center justify-center text-xs tabular-nums text-[var(--text-2)]">
							{#if active}
								<Play class="h-3 w-3 fill-[var(--accent)] text-[var(--accent)]" />
							{:else}
								{i + 1}
							{/if}
						</div>
						<VideoThumbnail video={pv} class="h-12 w-[86px] shrink-0" />
						<div class="min-w-0 flex-1">
							<h3 class="line-clamp-2 text-xs font-medium leading-snug {active ? 'text-[var(--accent)]' : 'text-[var(--text)]'}">
								{pv.title}
							</h3>
							<span class="block truncate text-xs text-[var(--text-2)]">
								{pv.uploader?.username || 'Unknown'}
							</span>
						</div>
					</a>
				{/each}
			</div>
		</div>
	{/if}

	<div class="flex items-center justify-between border-b border-[var(--border)] pb-2">
		<h2 class="text-sm font-semibold text-[var(--text)]">Up next</h2>
		<Button
			variant="ghost"
			size="icon-xs"
			onclick={refreshSuggestions}
			title="Refresh recommendations"
			aria-label="Refresh recommendations"
		>
			<RotateCw class="h-3.5 w-3.5 {suggestionsQuery.isFetching ? 'animate-spin' : ''}" />
		</Button>
	</div>

	{#if suggestionsQuery.isPending}
		<div class="grid grid-cols-1 gap-x-4 gap-y-6 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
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
	{:else if suggestionVideos.length > 0}
		<div class="grid grid-cols-1 gap-x-4 gap-y-6 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
			{#each suggestionVideos as nextVideo (nextVideo.id || nextVideo.fileId)}
				{@const uname = nextVideo.uploader?.username || nextVideo.uploader_username || 'Unknown'}
				{@const avatar = resolveAvatar(nextVideo.uploader?.avatar || nextVideo.uploader_avatar, uname)}
				<a
					href={`/watch/${nextVideo.fileId || nextVideo.id}`}
					class="group flex min-w-0 flex-col gap-2 rounded-[6px]"
				>
					<VideoThumbnail video={nextVideo} class="aspect-video w-full">
						<WatchLaterButton videoId={nextVideo.id} />
						{#if nextVideo.duration}
							<span class="absolute right-1.5 bottom-1.5 rounded-[6px] bg-[#121416]/85 px-1.5 py-0.5 text-xs font-medium leading-4 tabular-nums text-[#eceef0]">
								{formatDuration(nextVideo.duration)}
							</span>
						{/if}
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
								title={nextVideo.title}
							>
								{nextVideo.title}
							</h3>
							<p class="truncate text-xs text-[var(--text-2)]">{uname}</p>
							<p class="text-xs tabular-nums text-[var(--text-2)]">
								{formatViews(nextVideo.views)} views · {formatTimeAgo(
									nextVideo.createdAt || nextVideo.created_at
								)}
							</p>
						</div>
					</div>
				</a>
			{/each}
		</div>

		{#if suggestionsQuery.hasNextPage}
			<div use:infiniteScroll class="flex justify-center py-3">
				{#if suggestionsQuery.isFetchingNextPage}
					<Loader2 class="h-4 w-4 animate-spin text-[var(--text-2)]" />
				{/if}
			</div>
		{/if}
	{:else}
		<p class="py-4 text-sm text-[var(--text-2)]">No recommendations available.</p>
	{/if}
</section>
