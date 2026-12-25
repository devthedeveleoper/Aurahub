<script lang="ts">
	import { tick } from 'svelte';
	import type { Snapshot } from './$types';
	import { fetchApi } from '#lib/postbox';
	import { resolveAvatar } from '#lib/avatar';
	import { getContentMode } from '#lib/gatekeeper.svelte';
	import { ThumbsUp, MessageSquare, Share2, Check, Loader2 } from 'lucide-svelte';

	const contentModeState = getContentMode();
	import { createInfiniteQuery, useQueryClient } from '@tanstack/svelte-query';
	import { Button } from '#lib/components/ui/button';

	const queryClient = useQueryClient();

	let activeIndex = $state(0);
	let copiedId = $state<string | null>(null);
	let containerRef: HTMLDivElement;

	export const snapshot: Snapshot<{ activeIndex: number; scrollTop: number }> = {
		capture: () => ({
			activeIndex,
			scrollTop: containerRef?.scrollTop ?? 0
		}),
		restore: (value) => {
			if (typeof value?.activeIndex === 'number') activeIndex = value.activeIndex;
			if (typeof value?.scrollTop === 'number' && value.scrollTop > 0) {
				tick().then(() => {
					requestAnimationFrame(() => {
						if (containerRef) containerRef.scrollTop = value.scrollTop;
					});
				});
			}
		}
	};

	const shortsQuery = createInfiniteQuery(
		() => ({
			queryKey: ['shorts', contentModeState.isAdult],
			queryFn: async ({ pageParam = 1 }) => {
				const res = await fetchApi(`/videos?type=short&limit=10&page=${pageParam}`);
				return {
					videos: res.videos || res.data || [],
					currentPage: res.currentPage || pageParam,
					totalPages: res.totalPages || 1
				};
			},
			getNextPageParam: (lastPage) =>
				lastPage.currentPage < lastPage.totalPages ? lastPage.currentPage + 1 : undefined,
			initialPageParam: 1
		}),
		() => queryClient
	);

	let shorts = $derived(shortsQuery.data?.pages.flatMap((p) => p.videos) || []);
	let hasMore = $derived(shortsQuery.hasNextPage);

	function handleScroll() {
		if (!containerRef) return;
		const { scrollTop, clientHeight, scrollHeight } = containerRef;
		const newIndex = Math.round(scrollTop / clientHeight);
		if (newIndex !== activeIndex) activeIndex = newIndex;
		if (
			hasMore &&
			!shortsQuery.isFetchingNextPage &&
			scrollTop + clientHeight >= scrollHeight - clientHeight * 2
		) {
			shortsQuery.fetchNextPage();
		}
	}

	function handleShare(id: string) {
		navigator.clipboard?.writeText(`${window.location.origin}/watch/${id}`).catch(() => {});
		copiedId = id;
		setTimeout(() => {
			if (copiedId === id) copiedId = null;
		}, 2000);
	}
</script>

<svelte:head>
	<title>Shorts - Aurahub</title>
</svelte:head>

<div
	class="mx-auto h-[calc(100dvh-8.5rem)] min-h-[360px] w-full max-w-[440px] snap-y snap-mandatory overflow-y-scroll rounded-[6px] border border-[var(--border)] bg-[#0a0b0d] [scrollbar-width:none] md:h-[calc(100dvh-6rem)]"
	bind:this={containerRef}
	onscroll={handleScroll}
>
	{#if shortsQuery.isPending}
		<div class="flex h-full w-full items-center justify-center text-[#9ba3ab]">
			<Loader2 class="h-6 w-6 animate-spin" />
		</div>
	{:else if shortsQuery.isError}
		<div class="flex h-full w-full flex-col items-center justify-center gap-3 p-6 text-center text-[#eceef0]" role="alert">
			<p class="text-sm text-[var(--danger)]">{shortsQuery.error?.message || 'Failed to load shorts.'}</p>
			<Button variant="outline" size="sm" onclick={() => shortsQuery.refetch()}>Retry</Button>
		</div>
	{:else if shorts.length === 0}
		<div class="flex h-full w-full flex-col items-center justify-center p-6 text-center text-[#eceef0]">
			<h2 class="text-base font-semibold">No shorts available</h2>
			<p class="mt-1 text-sm text-[#9ba3ab]">Short videos appear here once uploaded.</p>
			<Button variant="outline" size="sm" class="mt-4" href="/">Back to home</Button>
		</div>
	{:else}
		{#each shorts as short (short.id || short.fileId)}
			{@const sid = short.fileId || short.id}
			<div class="relative flex h-full w-full snap-start snap-always items-center justify-center bg-[#0a0b0d]">
				<iframe
					src={`https://streamtape.com/e/${sid}`}
					title={short.title}
					class="h-full w-full border-0 object-cover"
					allowfullscreen
					allow="autoplay"
				></iframe>

				<div class="pointer-events-none absolute inset-x-0 bottom-0 flex items-end justify-between bg-[#0a0b0d]/80 px-4 py-3 text-[#eceef0]">
					<div class="pointer-events-auto min-w-0 flex-1 pr-14">
						<a href={`/profile/${short.uploader?.username}`} class="mb-1.5 flex items-center gap-2">
							<img
								src={resolveAvatar(short.uploader?.avatar, short.uploader?.username)}
								alt={short.uploader?.username}
								class="h-7 w-7 rounded-full object-cover"
							/>
							<span class="truncate text-xs font-semibold">{short.uploader?.username}</span>
						</a>
						<a href={`/watch/${sid}`}>
							<h3 class="line-clamp-2 text-sm font-medium leading-snug hover:text-[#7c9dff]" title={short.title}>
								{short.title}
							</h3>
						</a>
					</div>
				</div>

				<div class="absolute right-3 bottom-20 flex flex-col items-center gap-3 text-[#eceef0]">
					<a
						href={`/watch/${sid}`}
						class="flex flex-col items-center gap-1"
						aria-label="Likes"
					>
						<span class="flex h-9 w-9 items-center justify-center rounded-[6px] bg-[#1c1f23]/90 text-[#eceef0] hover:bg-[#2c3137]">
							<ThumbsUp class="h-4 w-4" />
						</span>
						<span class="text-xs tabular-nums">{short.likesCount || 0}</span>
					</a>
					<a
						href={`/watch/${sid}`}
						class="flex flex-col items-center gap-1"
						aria-label="Comments"
					>
						<span class="flex h-9 w-9 items-center justify-center rounded-[6px] bg-[#1c1f23]/90 text-[#eceef0] hover:bg-[#2c3137]">
							<MessageSquare class="h-4 w-4" />
						</span>
						<span class="text-xs tabular-nums">{short.commentCount || 0}</span>
					</a>
					<button
						type="button"
						onclick={() => handleShare(sid)}
						class="flex cursor-pointer flex-col items-center gap-1"
						aria-label="Share"
					>
						<span class="flex h-9 w-9 items-center justify-center rounded-[6px] bg-[#1c1f23]/90 text-[#eceef0] hover:bg-[#2c3137]">
							{#if copiedId === sid}
								<Check class="h-4 w-4 text-[#7c9dff]" />
							{:else}
								<Share2 class="h-4 w-4" />
							{/if}
						</span>
						<span class="text-xs">{copiedId === sid ? 'Copied' : 'Share'}</span>
					</button>
				</div>
			</div>
		{/each}

		{#if shortsQuery.isFetchingNextPage}
			<div class="flex h-24 w-full snap-start items-center justify-center bg-[#0a0b0d] text-[#9ba3ab]">
				<Loader2 class="h-5 w-5 animate-spin" />
			</div>
		{/if}
	{/if}
</div>
