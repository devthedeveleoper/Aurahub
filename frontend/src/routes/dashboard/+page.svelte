<script lang="ts">
	import { tick } from 'svelte';
	import type { Snapshot } from './$types';
	import { page } from '$app/state';
	import { goto, pushState } from '$app/navigation';
	import { fetchApi } from '#lib/postbox';
	import { getResident } from '#lib/resident.svelte';
	import VideoThumbnail from '#lib/components/StampFrame.svelte';

	const userState = getResident();
	import { BarChart, Upload, Trash2, Edit } from 'lucide-svelte';
	import { createQuery, createMutation, useQueryClient } from '@tanstack/svelte-query';
	import EditVideoModal from '#lib/components/TinkerBench.svelte';
	import { Button } from '#lib/components/ui/button';
	import { Skeleton } from '#lib/components/ui/skeleton';

	const queryClient = useQueryClient();

	let selectedVideos: Set<string> = $state(new Set());
	let currentPage = $state(1);
	let pageSize = $state(10);

	export const snapshot: Snapshot<{ currentPage: number; pageSize: number; scrollY: number }> = {
		capture: () => ({
			currentPage,
			pageSize,
			scrollY: typeof window !== 'undefined' ? window.scrollY : 0
		}),
		restore: (value) => {
			if (typeof value?.pageSize === 'number' && value.pageSize > 0) pageSize = value.pageSize;
			if (typeof value?.currentPage === 'number' && value.currentPage >= 1) {
				currentPage = value.currentPage;
			}
			if (typeof value?.scrollY === 'number' && value.scrollY > 0) {
				tick().then(() => {
					requestAnimationFrame(() => {
						window.scrollTo({ top: value.scrollY, behavior: 'instant' });
					});
				});
			}
		}
	};

	const dashboardQuery = createQuery(
		() => ({
			queryKey: ['dashboard', currentPage, pageSize],
			queryFn: async () => {
				if (!userState.user && userState.isLoaded) {
					goto('/login');
					return { videos: [], total: 0, totalPages: 1, hasMore: false };
				}
				const dashRes = await fetchApi(
					`/creator/dashboard?limit=${pageSize}&page=${currentPage}`
				).catch(() => ({ videos: [], total: 0, totalPages: 1, hasMore: false }));
				return {
					videos: dashRes?.videos || [],
					total: dashRes?.total ?? (dashRes?.videos?.length || 0),
					totalPages: dashRes?.totalPages || 1,
					hasMore: dashRes?.hasMore || false
				};
			}
		}),
		() => queryClient
	);

	let totalPages = $derived(dashboardQuery.data?.totalPages || 1);
	let totalVideos = $derived(dashboardQuery.data?.total ?? 0);
	let editingVideo = $derived(
		page.state.editingVideoId
			? (dashboardQuery.data?.videos?.find((v: any) => v.id === page.state.editingVideoId) ?? null)
			: null
	);
	let editModalOpen = $derived(!!editingVideo);

	function getPageNumbers(page: number, total: number): (number | '...')[] {
		if (total <= 7) return Array.from({ length: total }, (_, i) => i + 1);
		const pages: (number | '...')[] = [1];
		if (page > 3) pages.push('...');
		const start = Math.max(2, page - 1);
		const end = Math.min(total - 1, page + 1);
		for (let i = start; i <= end; i++) pages.push(i);
		if (page < total - 2) pages.push('...');
		pages.push(total);
		return pages;
	}

	const bulkDeleteMutation = createMutation(
		() => ({
			mutationFn: async (videoIds: string[]) => {
				return await fetchApi('/creator/videos/bulk', {
					method: 'DELETE',
					body: JSON.stringify({ videoIds })
				});
			},
			onSuccess: (_data, deletedIds) => {
				const pageCount = dashboardQuery.data?.videos?.length ?? 0;
				if (deletedIds.length >= pageCount && currentPage > 1) {
					currentPage -= 1;
				}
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
		const videos = dashboardQuery.data?.videos || [];
		if (selectedVideos.size === videos.length) {
			selectedVideos = new Set();
		} else {
			selectedVideos = new Set(videos.map((v: any) => v.id));
		}
	}

	function changePage(newPage: number) {
		if (newPage < 1 || newPage > totalPages || newPage === currentPage) return;
		currentPage = newPage;
		selectedVideos = new Set(); // Clear selection on page change
		window.scrollTo({ top: 0, behavior: 'smooth' });
	}

	function changePageSize(e: Event) {
		const next = Number((e.target as HTMLSelectElement).value);
		if (!next || next === pageSize) return;
		pageSize = next;
		currentPage = 1;
		selectedVideos = new Set();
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
										checked={dashboardQuery.data.videos.length > 0 &&
											selectedVideos.size === dashboardQuery.data.videos.length}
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
							{#if dashboardQuery.data.videos.length === 0}
								<tr>
									<td colspan="7" class="px-4 py-10 text-center text-sm text-[var(--text-2)]">
										No videos uploaded yet.
									</td>
								</tr>
							{/if}
							{#each dashboardQuery.data.videos as video (video.id)}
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

				<!-- Pagination Controls -->
				<div class="flex flex-col gap-3 border-t border-[var(--border)] pt-4 sm:flex-row sm:items-center sm:justify-between">
					<div class="flex items-center gap-3 text-xs text-[var(--text-2)]">
						<span class="tabular-nums">
							Page {currentPage} of {totalPages} ({totalVideos} videos)
						</span>
						<select
							value={pageSize}
							onchange={changePageSize}
							aria-label="Videos per page"
							class="h-8 rounded-[6px] border border-[var(--border)] bg-[var(--bg)] px-2 text-xs text-[var(--text)]"
						>
							<option value={10}>10 / page</option>
							<option value={20}>20 / page</option>
							<option value={50}>50 / page</option>
							<option value={100}>100 / page</option>
						</select>
					</div>

					<div class="flex flex-wrap items-center gap-1">
						<Button
							variant="outline"
							size="sm"
							onclick={() => changePage(currentPage - 1)}
							disabled={currentPage <= 1 || dashboardQuery.isFetching}
						>
							Previous
						</Button>

						{#each getPageNumbers(currentPage, totalPages) as p}
							{#if p === '...'}
								<span class="px-1.5 text-xs text-[var(--text-2)]">…</span>
							{:else}
								<Button
									variant={p === currentPage ? 'default' : 'outline'}
									size="sm"
									onclick={() => changePage(p)}
									disabled={dashboardQuery.isFetching}
									class="min-w-8 px-2 tabular-nums"
								>
									{p}
								</Button>
							{/if}
						{/each}

						<Button
							variant="outline"
							size="sm"
							onclick={() => changePage(currentPage + 1)}
							disabled={currentPage >= totalPages || dashboardQuery.isFetching}
						>
							Next
						</Button>
					</div>
				</div>
			</div>
		{/if}
	</div>
</div>

<EditVideoModal
	bind:open={() => editModalOpen, (open) => { if (!open) closeEditModal(); }}
	video={editingVideo}
/>
