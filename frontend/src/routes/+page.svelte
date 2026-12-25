<script lang="ts">
	import { tick } from 'svelte';
	import type { Snapshot } from './$types';
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { fetchApi } from '#lib/postbox';
	import { getContentMode } from '#lib/gatekeeper.svelte';
	import VideoThumbnail from '#lib/components/StampFrame.svelte';

	const contentModeState = getContentMode();
	import WatchLaterButton from '#lib/components/BookmarkPin.svelte';
	import { RotateCw } from 'lucide-svelte';
	import { createQuery, useQueryClient } from '@tanstack/svelte-query';
	import { Skeleton } from '#lib/components/ui/skeleton';
	import { Button } from '#lib/components/ui/button';

	const queryClient = useQueryClient();

	let currentPage = $derived(Number(page.url.searchParams.get('page')) || 1);
	const limit = 16;

	function generateSeed(): string {
		return Math.random().toString(36).substring(2, 10);
	}

	let feedSeed = $state<string>(generateSeed());

	export const snapshot: Snapshot<{ feedSeed: string; scrollY: number }> = {
		capture: () => ({
			feedSeed,
			scrollY: typeof window !== 'undefined' ? window.scrollY : 0
		}),
		restore: (value) => {
			if (value?.feedSeed) feedSeed = value.feedSeed;
			if (typeof value?.scrollY === 'number' && value.scrollY > 0) {
				tick().then(() => {
					requestAnimationFrame(() => {
						window.scrollTo({ top: value.scrollY, behavior: 'instant' });
					});
				});
			}
		}
	};

	function refreshFeed() {
		feedSeed = generateSeed();
		queryClient.invalidateQueries({ queryKey: ['videos'] });
		if (currentPage !== 1) {
			goToPage(1);
		}
	}

	let query = createQuery(
		() => ({
			queryKey: ['videos', currentPage, limit, contentModeState.isAdult, feedSeed],
			queryFn: async () => {
				const seedParam = feedSeed ? `&seed=${feedSeed}` : '';
				return await fetchApi(
					`/videos?type=standard&page=${currentPage}&limit=${limit}&sort=recommended${seedParam}`
				);
			}
		}),
		() => queryClient
	);

	function goToPage(p: number) {
		const totalPages = query.data?.totalPages || 1;
		if (p < 1 || p > totalPages) return;
		const url = new URL(page.url.toString());
		url.searchParams.set('page', p.toString());
		goto(url.toString());
	}

	function getVisiblePages(current: number, total: number) {
		let start = Math.max(1, current - 2);
		let end = Math.min(total, current + 2);
		if (current <= 3) end = Math.min(total, 5);
		if (current >= total - 2) start = Math.max(1, total - 4);
		const pages = [];
		for (let i = start; i <= end; i++) pages.push(i);
		return pages;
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

	function formatDuration(seconds: number) {
		if (!seconds) return '';
		const h = Math.floor(seconds / 3600);
		const m = Math.floor((seconds % 3600) / 60);
		const s = Math.floor(seconds % 60);
		if (h > 0) return `${h}:${m.toString().padStart(2, '0')}:${s.toString().padStart(2, '0')}`;
		return `${m}:${s.toString().padStart(2, '0')}`;
	}

	let standardVideos = $derived((query.data?.videos || []).filter((v: any) => !v.isShort));
</script>

<svelte:head>
	<title>{contentModeState.isAdult ? '18+ feed - Aurahub' : 'Aurahub'}</title>
</svelte:head>

<div class="space-y-4 pb-8">
	<div class="flex items-center justify-between gap-3">
		<div class="flex items-center gap-2 min-w-0">
			<h1 class="text-base font-semibold text-[var(--text)]">
				{contentModeState.isAdult ? '18+ feed' : 'Home'}
			</h1>
			{#if contentModeState.isAdult}
				<span class="rounded-[6px] border border-[var(--border)] bg-[var(--surface)] px-1.5 py-0.5 text-xs font-medium tabular-nums text-[var(--text-2)]">
					18+
				</span>
			{/if}
		</div>
		<Button variant="outline" size="sm" onclick={refreshFeed} disabled={query.isFetching}>
			<RotateCw class="h-3.5 w-3.5 {query.isFetching ? 'animate-spin' : ''}" />
			<span>Refresh</span>
		</Button>
	</div>

	{#if query.isPending}
		<div class="grid grid-cols-1 gap-x-4 gap-y-6 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4" aria-busy="true" aria-label="Loading videos">
			{#each Array(12) as _}
				<div class="flex flex-col gap-2">
					<Skeleton class="aspect-video w-full" />
					<div class="flex items-start gap-2.5">
						<Skeleton class="h-8 w-8 shrink-0 rounded-full" />
						<div class="flex-1 space-y-1.5">
							<Skeleton class="h-3.5 w-11/12" />
							<Skeleton class="h-3.5 w-2/3" />
							<Skeleton class="h-3 w-1/2" />
						</div>
					</div>
				</div>
			{/each}
		</div>
	{:else if query.isError}
		<div class="max-w-lg border-y border-[var(--border)] py-8" role="alert">
			<h2 class="text-base font-semibold text-[var(--danger)]">Could not load videos</h2>
			<p class="mt-1 text-sm text-[var(--text-2)]">{query.error.message}</p>
			<Button variant="outline" size="sm" class="mt-3" onclick={() => query.refetch()}>
				Retry
			</Button>
		</div>
	{:else if standardVideos.length === 0}
		<div class="max-w-lg border-y border-[var(--border)] py-8">
			<h2 class="text-base font-semibold text-[var(--text)]">No videos yet</h2>
			<p class="mt-1 text-sm text-[var(--text-2)]">
				Videos appear here as soon as creators publish them.
			</p>
			<div class="mt-3 flex gap-2">
				<Button size="sm" href="/upload">Upload video</Button>
				<Button variant="outline" size="sm" onclick={refreshFeed}>Refresh</Button>
			</div>
		</div>
	{:else}
		<!-- 16:9 thumbnail grid — no card boxes, no shadows -->
		<div class="grid grid-cols-1 gap-x-4 gap-y-6 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
			{#each standardVideos as video (video.id || video.fileId)}
				{@const uname = video.uploader?.username || video.uploader_username || 'Unknown'}
				{@const avatar = video.uploader?.avatar || video.uploader_avatar || `https://api.dicebear.com/7.x/identicon/svg?seed=${encodeURIComponent(uname)}`}
				<a
					href={`/watch/${video.fileId || video.id}`}
					class="group flex min-w-0 flex-col gap-2 rounded-[6px]"
				>
					<VideoThumbnail {video} class="aspect-video w-full">
						<WatchLaterButton videoId={video.id} />
						{#if video.duration}
							<span class="absolute right-1.5 bottom-1.5 rounded-[6px] bg-[#121416]/85 px-1.5 py-0.5 text-xs font-medium leading-4 tabular-nums text-[#eceef0]">
								{formatDuration(video.duration)}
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

		{#if (query.data?.totalPages || 1) > 1}
			<div class="mt-6 flex flex-wrap items-center justify-between gap-3 border-t border-[var(--border)] pt-4 text-xs text-[var(--text-2)]">
				<span class="tabular-nums">
					Page {currentPage} of {query.data.totalPages}
				</span>
				<nav class="flex items-center gap-1" aria-label="Pagination">
					<Button
						variant="outline"
						size="sm"
						disabled={currentPage === 1}
						onclick={() => goToPage(currentPage - 1)}
					>
						Previous
					</Button>
					{#each getVisiblePages(currentPage, query.data.totalPages) as p}
						<Button
							variant={currentPage === p ? 'default' : 'outline'}
							size="sm"
							onclick={() => goToPage(p)}
							class="min-w-8 px-2 tabular-nums"
						>
							{p}
						</Button>
					{/each}
					<Button
						variant="outline"
						size="sm"
						disabled={currentPage === query.data.totalPages}
						onclick={() => goToPage(currentPage + 1)}
					>
						Next
					</Button>
				</nav>
			</div>
		{/if}
	{/if}
</div>
