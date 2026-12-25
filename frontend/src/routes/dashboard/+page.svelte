<script lang="ts">
	import { tick } from 'svelte';
	import type { Snapshot } from './$types';
	import { page } from '$app/state';
	import { goto, pushState } from '$app/navigation';
	import { fetchApi } from '#lib/postbox';
	import { infiniteScroll } from '#lib/actions';
	import { getResident } from '#lib/resident.svelte';
	import VideoThumbnail from '#lib/components/StampFrame.svelte';

	const userState = getResident();
	import { BarChart, Upload, Trash2, Edit, Loader2 } from 'lucide-svelte';
	import { createInfiniteQuery, createMutation, useQueryClient } from '@tanstack/svelte-query';
	import EditVideoModal from '#lib/components/TinkerBench.svelte';
	import { Button } from '#lib/components/ui/button';
	import { Skeleton } from '#lib/components/ui/skeleton';

	const queryClient = useQueryClient();
	const pageSize = 20;

	let selectedVideos: Set<string> = $state(new Set());

	export const snapshot: Snapshot<{ scrollY: number }> = {
		capture: () => ({
			scrollY: typeof window !== 'undefined' ? window.scrollY : 0
		}),
		restore: (value) => {
			if (typeof value?.scrollY === 'number' && value.scrollY > 0) {
				tick().then(() => {
					requestAnimationFrame(() => {
						window.scrollTo({ top: value.scrollY, behavior: 'instant' });
					});
				});
			}
		}
	};

	const dashboardQuery = createInfiniteQuery(
		() => ({
			queryKey: ['dashboard', pageSize],
			queryFn: async ({ pageParam = 1 }) => {
				if (!userState.user && userState.isLoaded) {
					goto('/login');
					return { videos: [], page: 1, total: 0, totalPages: 1, hasMore: false };
				}
				const dashRes = await fetchApi(
					`/creator/dashboard?limit=${pageSize}&page=${pageParam}`
				).catch(() => ({ videos: [], page: pageParam, total: 0, totalPages: 1, hasMore: false }));
				return {
					videos: dashRes?.videos || [],
					page: dashRes?.page ?? pageParam,
					total: dashRes?.total ?? (dashRes?.videos?.length || 0),
					totalPages: dashRes?.totalPages || 1,
					hasMore: dashRes?.hasMore ?? (dashRes?.page ?? pageParam) < (dashRes?.totalPages || 1)
				};
			},
			getNextPageParam: (lastPage: any) =>
				lastPage.hasMore || lastPage.page < lastPage.totalPages ? lastPage.page + 1 : undefined,
			initialPageParam: 1
		}),
		() => queryClient
	);

	let dashboardVideos = $derived.by(() => {
		const seen = new Set<string>();
		const list: any[] = [];
		for (const p of dashboardQuery.data?.pages || []) {
			for (const v of p?.videos || []) {
				const key = String(v.id || v.fileId);
				if (!key || seen.has(key)) continue;
				seen.add(key);
				list.push(v);
			}
		}
		return list;
	});
	let totalVideos = $derived(dashboardQuery.data?.pages?.[0]?.total ?? dashboardVideos.length);
	let editingVideo = $derived(
		page.state.editingVideoId
			? (dashboardVideos.find((v: any) => v.id === page.state.editingVideoId) ?? null)
			: null
	);
	let editModalOpen = $derived(!!editingVideo);

	const bulkDeleteMutation = createMutation(
		() => ({
			mutationFn: async (videoIds: string[]) => {
				return await fetchApi('/creator/videos/bulk', {
					method: 'DELETE',
					body: JSON.stringify({ videoIds })
				});
			},
			onSuccess: () => {
				selectedVideos = new Set();
				queryClient.invalidateQueries({ queryKey: ['dashboard'] });
			}
		}),
		() => queryClient
	);

	const bulkVisibilityMutation = createMutation(
		() => ({
			mutationFn: async ({ videoIds, visibility }: { videoIds: string[]; visibility: string }) => {
				return await fetchApi('/creator/videos/bulk', {
					method: 'PUT',
					body: JSON.stringify({ videoIds, visibility })
				});
			},
			onSuccess: () => {
				selectedVideos = new Set();
				queryClient.invalidateQueries({ queryKey: ['dashboard'] });
			}
		}),
		() => queryClient
	);

	const bulkAdultMutation = createMutation(
		() => ({
			mutationFn: async ({ videoIds, isAdult }: { videoIds: string[]; isAdult: boolean }) => {
				return await fetchApi('/creator/videos/bulk-adult', {
					method: 'PUT',
					body: JSON.stringify({ videoIds, isAdult })
				});
			},
			onSuccess: () => {
				selectedVideos = new Set();
				queryClient.invalidateQueries({ queryKey: ['dashboard'] });
			}
		}),
		() => queryClient
	);

	function toggleSelection(id: string) {
		const newSet = new Set(selectedVideos);
		if (newSet.has(id)) {
			newSet.delete(id);
		} else {
			newSet.add(id);
		}
		selectedVideos = newSet;
	}

	function toggleAll() {
		if (selectedVideos.size === dashboardVideos.length) {
			selectedVideos = new Set();
		} else {
			selectedVideos = new Set(dashboardVideos.map((v: any) => v.id));
		}
	}

	function openEditModal(video: any) {
		if (!video?.id) return;
		pushState('', { ...page.state, editingVideoId: video.id });
	}

	function closeEditModal() {
		if (page.state.editingVideoId) history.back();
	}

	function handleBulkDelete() {
		if (selectedVideos.size === 0) return;
		if (!confirm(`Are you sure you want to delete ${selectedVideos.size} videos?`)) return;
		bulkDeleteMutation.mutate(Array.from(selectedVideos));
	}

	function handleBulkVisibility(visibility: string) {
		if (selectedVideos.size === 0) return;
		bulkVisibilityMutation.mutate({ videoIds: Array.from(selectedVideos), visibility });
	}

	function handleBulkAdult(isAdult: boolean) {
		if (selectedVideos.size === 0) return;
		bulkAdultMutation.mutate({ videoIds: Array.from(selectedVideos), isAdult });
	}

	function formatDuration(seconds: number) {
		if (!seconds) return '0:00';
		const m = Math.floor(seconds / 60);
		const s = Math.floor(seconds % 60);
		return `${m}:${s.toString().padStart(2, '0')}`;
	}
</script>

<svelte:head>
	<title>Creator dashboard - Aurahub</title>
</svelte:head>

<div class="space-y-5 pb-8">
	<div class="flex flex-wrap items-end justify-between gap-3 border-b border-[var(--border)] pb-3">
		<div>
			<h1 class="text-xl font-semibold text-[var(--text)]">Creator dashboard</h1>
			<p class="mt-0.5 text-xs text-[var(--text-2)]">
				Manage your videos, metadata, and visibility.
			</p>
		</div>
		<div class="flex items-center gap-2">
			<Button variant="outline" size="sm" href="/analytics">
				<BarChart class="h-3.5 w-3.5" />
				Analytics
			</Button>
			<Button size="sm" href="/upload">
				<Upload class="h-3.5 w-3.5" />
				Upload video
			</Button>
		</div>
	</div>

	<div class="min-h-[360px]">
		{#if dashboardQuery.isPending}
			<div class="space-y-2" aria-busy="true">
				{#each Array(6) as _}
					<Skeleton class="h-14 w-full" />
				{/each}
			</div>
		{:else if dashboardQuery.isError}
			<div class="max-w-lg border-y border-[var(--border)] py-8" role="alert">
				<h2 class="text-base font-semibold text-[var(--danger)]">Could not load videos</h2>
				<p class="mt-1 text-sm text-[var(--text-2)]">{dashboardQuery.error.message || 'Failed to load dashboard data.'}</p>
				<Button variant="outline" size="sm" class="mt-3" onclick={() => dashboardQuery.refetch()}>Retry</Button>
			</div>
		{:else}
			<div class="space-y-3">
				{#if selectedVideos.size > 0}
					<div class="flex flex-wrap items-center gap-2 rounded-[6px] border border-[var(--border)] bg-[var(--surface)] px-3 py-2">
						<span class="text-xs font-semibold tabular-nums text-[var(--text)]">{selectedVideos.size} selected</span>
						<div class="mx-1 hidden h-4 w-px bg-[var(--border)] sm:block"></div>
						<Button
							variant="outline"
							size="xs"
							onclick={() => handleBulkVisibility('public')}
							disabled={bulkVisibilityMutation.isPending || bulkAdultMutation.isPending}
						>
							Make public
						</Button>
						<Button
							variant="outline"
							size="xs"
							onclick={() => handleBulkVisibility('private')}
							disabled={bulkVisibilityMutation.isPending || bulkAdultMutation.isPending}
						>
							Make private
						</Button>
						<Button
							variant="outline"
							size="xs"
							onclick={() => handleBulkAdult(true)}
							disabled={bulkVisibilityMutation.isPending || bulkAdultMutation.isPending}
						>
							Mark 18+
						</Button>
						<Button
							variant="outline"
							size="xs"
							onclick={() => handleBulkAdult(false)}
							disabled={bulkVisibilityMutation.isPending || bulkAdultMutation.isPending}
						>
							Mark general
						</Button>
						<Button
							variant="destructive"
							size="xs"
							class="sm:ml-auto"
							onclick={handleBulkDelete}
							disabled={bulkDeleteMutation.isPending}
						>
							<Trash2 class="h-3.5 w-3.5" />
							Delete
						</Button>
					</div>
				{/if}

				<div class="w-full overflow-x-auto rounded-[6px] border border-[var(--border)] bg-[var(--bg)]">
					<table class="w-full text-left text-sm whitespace-nowrap md:whitespace-normal">
						<thead class="border-b border-[var(--border)] bg-[var(--surface)] text-xs font-medium text-[var(--text-2)]">
							<tr>
								<th class="w-10 px-3 py-2.5 text-center">
									<input
										type="checkbox"
										aria-label="Select all videos on page"
										class="h-4 w-4 accent-[var(--accent)]"
										checked={dashboardVideos.length > 0 &&
											selectedVideos.size === dashboardVideos.length}
										onchange={toggleAll}
									/>
								</th>
								<th class="px-3 py-2.5">Video</th>
								<th class="px-3 py-2.5">Category</th>
								<th class="px-3 py-2.5">Visibility</th>
								<th class="px-3 py-2.5">Views</th>
								<th class="px-3 py-2.5">Date</th>
								<th class="px-3 py-2.5 text-right">Actions</th>
							</tr>
						</thead>
						<tbody class="divide-y divide-[var(--border)]">
							{#if dashboardVideos.length === 0}
								<tr>
									<td colspan="7" class="px-4 py-10 text-center text-sm text-[var(--text-2)]">
										No videos uploaded yet.
									</td>
								</tr>
							{/if}
							{#each dashboardVideos as video (video.id)}
								<tr class="transition-colors duration-150 hover:bg-[var(--surface)]/50">
									<td class="px-3 py-2.5 text-center">
										<input
											type="checkbox"
											aria-label={`Select ${video.title}`}
											class="h-4 w-4 accent-[var(--accent)]"
											checked={selectedVideos.has(video.id)}
											onchange={() => toggleSelection(video.id)}
										/>
									</td>
									<td class="px-3 py-2.5">
										<div class="flex min-w-[200px] max-w-md items-center gap-3">
											<VideoThumbnail {video} class="h-10 w-[72px] shrink-0" />
											<div class="min-w-0 flex-1">
												<a
													href={`/watch/${video.fileId || video.id}`}
													class="line-clamp-1 text-sm font-medium text-[var(--text)] hover:text-[var(--accent)]"
													title={video.title}
												>
													{video.title}
												</a>
												{#if video.duration}
													<span class="text-xs tabular-nums text-[var(--text-2)]">
														{formatDuration(video.duration)}
													</span>
												{/if}
											</div>
										</div>
									</td>
									<td class="px-3 py-2.5 text-xs text-[var(--text)]">
										{video.category || 'Other'}
									</td>
									<td class="px-3 py-2.5">
										<div class="flex flex-wrap items-center gap-1.5 text-xs">
											<span class="rounded-[6px] border border-[var(--border)] bg-[var(--surface)] px-1.5 py-0.5 text-[var(--text)]">
												{video.visibility || 'public'}
											</span>
											{#if video.isAdult}
												<span class="rounded-[6px] border border-[var(--border)] bg-[var(--bg)] px-1.5 py-0.5 tabular-nums text-[var(--text-2)]">
													18+
												</span>
											{/if}
										</div>
									</td>
									<td class="px-3 py-2.5 text-xs tabular-nums text-[var(--text-2)]">{video.views || 0}</td>
									<td class="px-3 py-2.5 text-xs tabular-nums text-[var(--text-2)]">
										{new Date(video.createdAt || video.created_at || Date.now()).toLocaleDateString()}
									</td>
									<td class="px-3 py-2.5 text-right">
										<Button
											variant="outline"
											size="xs"
											onclick={() => openEditModal(video)}
											title="Edit video metadata"
										>
											<Edit class="h-3.5 w-3.5" />
											<span>Edit</span>
										</Button>
									</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>

				<div class="flex flex-col items-center gap-2 border-t border-[var(--border)] pt-4 text-xs text-[var(--text-2)]">
					<span class="tabular-nums">
						Showing {dashboardVideos.length} of {totalVideos} videos
					</span>
					{#if dashboardQuery.hasNextPage}
						<div
							use:infiniteScroll={() => {
								if (dashboardQuery.hasNextPage && !dashboardQuery.isFetchingNextPage) {
									dashboardQuery.fetchNextPage();
								}
							}}
							class="flex items-center justify-center py-2"
						>
							{#if dashboardQuery.isFetchingNextPage}
								<span class="inline-flex items-center gap-2">
									<Loader2 class="h-4 w-4 animate-spin" />
									Loading more videos
								</span>
							{/if}
						</div>
					{/if}
				</div>
			</div>
		{/if}
	</div>
</div>

<EditVideoModal
	bind:open={() => editModalOpen, (open) => { if (!open) closeEditModal(); }}
	video={editingVideo}
/>
