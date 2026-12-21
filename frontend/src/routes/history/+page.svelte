<script lang="ts">
	import { fetchApi } from '#lib/api';
	import VideoThumbnail from '#lib/components/VideoThumbnail.svelte';
	import WatchLaterButton from '#lib/components/WatchLaterButton.svelte';
	import { Trash2 } from 'lucide-svelte';
	import { createQuery, createMutation, useQueryClient } from '@tanstack/svelte-query';
	import { Skeleton } from '#lib/components/ui/skeleton';
	import { Button } from '#lib/components/ui/button';

	const queryClient = useQueryClient();

	const historyQuery = createQuery(
		() => ({
			queryKey: ['history'],
			queryFn: async () => {
				const res = await fetchApi('/user/history');
				return res.history || res.videos || res.items || res || [];
			}
		}),
		() => queryClient
	);

	const deleteHistoryMutation = createMutation(
		() => ({
			mutationFn: async (videoId: string) => {
				await fetchApi(`/user/history/${videoId}`, { method: 'DELETE' });
			},
			onSuccess: () => queryClient.invalidateQueries({ queryKey: ['history'] })
		}),
		() => queryClient
	);

	const clearHistoryMutation = createMutation(
		() => ({
			mutationFn: async () => {
				await fetchApi('/user/history', { method: 'DELETE' });
			},
			onSuccess: () => queryClient.invalidateQueries({ queryKey: ['history'] })
		}),
		() => queryClient
	);

	function handleDelete(e: Event, videoId: string) {
		e.preventDefault();
		e.stopPropagation();
		deleteHistoryMutation.mutate(videoId);
	}

	function handleClearAll() {
		if (confirm('Clear your watch history?')) clearHistoryMutation.mutate();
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
</script>

<svelte:head>
	<title>History - Aurahub</title>
</svelte:head>

<div class="max-w-4xl space-y-5 pb-8">
	<div class="flex items-center justify-between gap-3 border-b border-[var(--border)] pb-3">
		<div>
			<h1 class="text-xl font-semibold text-[var(--text)]">History</h1>
			<p class="mt-0.5 text-xs text-[var(--text-2)]">Videos you have watched</p>
		</div>
		{#if historyQuery.data && historyQuery.data.length > 0}
			<Button variant="outline" size="sm" onclick={handleClearAll} disabled={clearHistoryMutation.isPending}>
				Clear all
			</Button>
		{/if}
	</div>

	{#if historyQuery.isPending}
		<div class="flex flex-col gap-4" aria-busy="true">
			{#each Array(5) as _}
				<div class="flex flex-col gap-3 sm:flex-row">
					<Skeleton class="aspect-video w-full shrink-0 sm:w-60" />
					<div class="flex-1 space-y-2 py-0.5">
						<Skeleton class="h-4 w-3/4" />
						<Skeleton class="h-3 w-1/3" />
					</div>
				</div>
			{/each}
		</div>
	{:else if historyQuery.isError}
		<div class="max-w-lg border-y border-[var(--border)] py-8" role="alert">
			<h2 class="text-base font-semibold text-[var(--danger)]">Could not load history</h2>
			<p class="mt-1 text-sm text-[var(--text-2)]">{historyQuery.error.message}</p>
			<Button variant="outline" size="sm" class="mt-3" onclick={() => historyQuery.refetch()}>Retry</Button>
		</div>
	{:else if !historyQuery.data || historyQuery.data.length === 0}
		<div class="max-w-lg border-y border-[var(--border)] py-8">
			<h2 class="text-base font-semibold text-[var(--text)]">No watch history</h2>
			<p class="mt-1 text-sm text-[var(--text-2)]">Videos you watch appear here.</p>
			<Button size="sm" class="mt-3" href="/">Browse videos</Button>
		</div>
	{:else}
		<div class="flex flex-col gap-4">
			{#each historyQuery.data as item}
				{@const video = item.video || item}
				{@const uname = video.uploader?.username || video.uploader_username || 'Unknown'}
				{@const avatar = video.uploader?.avatar || video.uploader_avatar || `https://api.dicebear.com/7.x/identicon/svg?seed=${encodeURIComponent(uname)}`}
				<a
					href={`/watch/${video.fileId || video.id}`}
					class="group relative flex min-w-0 flex-col gap-3 rounded-[6px] sm:flex-row"
				>
					<VideoThumbnail {video} class="aspect-video w-full shrink-0 sm:w-60">
						<WatchLaterButton videoId={video.id} />
					</VideoThumbnail>
					<div class="min-w-0 flex-1 pr-9">
						<h3
							class="line-clamp-2 text-sm font-semibold leading-snug text-[var(--text)] transition-colors duration-150 group-hover:text-[var(--accent)] sm:text-base"
							title={video.title}
						>
							{video.title}
						</h3>
						<div class="mt-1 flex items-center gap-2 text-xs text-[var(--text-2)]">
							<img src={avatar} alt={uname} loading="lazy" class="h-5 w-5 shrink-0 rounded-full object-cover" />
							<span class="truncate">{uname}</span>
						</div>
						<p class="mt-0.5 text-xs tabular-nums text-[var(--text-2)]">
							{formatViews(video.views)} views · Watched {formatTimeAgo(item.watchedAt || item.watched_at)}
						</p>
						{#if video.description}
							<p class="mt-1.5 line-clamp-2 text-xs text-[var(--text-2)]">{video.description}</p>
						{/if}
						<Button
							variant="ghost"
							size="icon-xs"
							class="absolute top-0 right-0 text-[var(--text-2)] hover:text-[var(--danger)]"
							onclick={(e: MouseEvent) => handleDelete(e, video.id || video.fileId)}
							title="Remove from history"
							aria-label="Remove from history"
						>
							<Trash2 class="h-3.5 w-3.5" />
						</Button>
					</div>
				</a>
			{/each}
		</div>
	{/if}
</div>
