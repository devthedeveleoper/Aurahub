<script lang="ts">
	import { fetchApi } from '#lib/postbox';
	import { Button } from '#lib/components/ui/button';
	import { Input } from '#lib/components/ui/input';
	import { Search, Loader2, Film, Tv, Check } from 'lucide-svelte';

	interface PickerItem {
		id: number;
		mediaType: 'movie' | 'tv';
		title: string;
		year?: number | null;
		overview?: string;
		posterUrl?: string | null;
		backdropUrl?: string | null;
	}

	interface AppliedMatch {
		title: string;
		description: string;
		thumbnailUrl: string;
		tags: string[];
	}

	let {
		videoId,
		initialQuery = '',
		hasDescription = false,
		onApplied
	}: {
		videoId: string;
		initialQuery?: string;
		hasDescription?: boolean;
		onApplied?: (applied: AppliedMatch) => void;
	} = $props();

	let searchQuery = $state('');
	let mediaFilter = $state<'multi' | 'movie' | 'tv'>('multi');
	let season = $state('');
	let episode = $state('');
	let overwriteDescription = $state(false);
	let isSearching = $state(false);
	let applyingId = $state<number | null>(null);
	let results = $state<PickerItem[]>([]);
	let hasSearched = $state(false);
	let errorMsg = $state('');
	let lastInitializedFor = '';

	$effect(() => {
		const key = `${videoId}:${initialQuery}`;
		if (key !== lastInitializedFor) {
			lastInitializedFor = key;
			// Clean common release suffixes so the first manual search hits cleanly
			searchQuery = initialQuery
				.replace(/\b(1080p|720p|480p|2160p|4k|web-?dl|webrip|bluray|hevc|x264|x265)\b.*$/i, '')
				.replace(/[._]/g, ' ')
				.replace(/^download\s*[:\-]?\s*/i, '')
				.trim();
			const epMatch = initialQuery.match(/\bS(\d{1,2})E(\d{1,3})\b/i);
			season = epMatch ? String(Number(epMatch[1])) : '';
			episode = epMatch ? String(Number(epMatch[2])) : '';
			overwriteDescription = !hasDescription;
			results = [];
			hasSearched = false;
			errorMsg = '';
		}
	});

	async function runSearch() {
		const q = searchQuery.trim();
		if (q.length < 2) {
			errorMsg = 'Enter at least 2 characters to search TMDB.';
			return;
		}
		isSearching = true;
		errorMsg = '';
		hasSearched = true;
		try {
			const params = new URLSearchParams({ q, type: mediaFilter });
			const res = await fetchApi(`/tmdb/search?${params.toString()}`);
			if (res?.configured === false) {
				errorMsg = 'TMDB credentials are not configured on the backend.';
				results = [];
				return;
			}
			results = res?.results || [];
		} catch (err: any) {
			errorMsg = err?.message || 'TMDB search failed.';
			results = [];
		} finally {
			isSearching = false;
		}
	}

	async function applyMatch(item: PickerItem) {
		applyingId = item.id;
		errorMsg = '';
		try {
			const parsedSe = item.mediaType === 'tv' && season.trim() ? Number(season) : null;
			const parsedEp = item.mediaType === 'tv' && episode.trim() ? Number(episode) : null;
			const res = await fetchApi(`/videos/${videoId}/tmdb`, {
				method: 'POST',
				body: JSON.stringify({
					tmdbId: item.id,
					mediaType: item.mediaType,
					season: parsedSe && Number.isFinite(parsedSe) ? parsedSe : null,
					episode: parsedEp && Number.isFinite(parsedEp) ? parsedEp : null,
					overwriteDescription
				})
			});
			if (res?.video) {
				onApplied?.(res.video);
			}
		} catch (err: any) {
			errorMsg = err?.message || 'Failed to apply TMDB metadata.';
		} finally {
			applyingId = null;
		}
	}
</script>

<div class="space-y-3 rounded-[6px] border border-[var(--border)] bg-[var(--bg)] p-3">
	<div class="flex flex-col gap-2 sm:flex-row">
		<div class="relative min-w-0 flex-1">
			<Search class="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-[var(--text-2)]" />
			<Input
				type="text"
				bind:value={searchQuery}
				placeholder="Search movie or TV show on TMDB..."
				class="h-8 pl-8 text-xs"
				onkeydown={(e: KeyboardEvent) => {
					if (e.key === 'Enter') {
						e.preventDefault();
						runSearch();
					}
				}}
			/>
		</div>
		<select
			bind:value={mediaFilter}
			class="h-8 rounded-[6px] border border-[var(--border)] bg-[var(--surface)] px-2 text-xs text-[var(--text)] focus:outline-none"
		>
			<option value="multi">All</option>
			<option value="tv">TV</option>
			<option value="movie">Movie</option>
		</select>
		<Button type="button" size="sm" class="h-8 shrink-0 text-xs" onclick={runSearch} disabled={isSearching}>
			{#if isSearching}
				<Loader2 class="h-3.5 w-3.5 animate-spin" />
			{:else}
				<Search class="h-3.5 w-3.5" />
			{/if}
			Search
		</Button>
	</div>

	<div class="flex flex-wrap items-center gap-3 text-xs text-[var(--text-2)]">
		<label class="flex items-center gap-1.5">
			<span>Season</span>
			<input
				type="number"
				min="1"
				max="99"
				bind:value={season}
				placeholder="-"
				class="h-7 w-14 rounded-[6px] border border-[var(--border)] bg-[var(--surface)] px-2 text-xs text-[var(--text)] tabular-nums"
			/>
		</label>
		<label class="flex items-center gap-1.5">
			<span>Episode</span>
			<input
				type="number"
				min="1"
				max="999"
				bind:value={episode}
				placeholder="-"
				class="h-7 w-14 rounded-[6px] border border-[var(--border)] bg-[var(--surface)] px-2 text-xs text-[var(--text)] tabular-nums"
			/>
		</label>
		<label class="flex cursor-pointer items-center gap-1.5">
			<input type="checkbox" bind:checked={overwriteDescription} class="h-3.5 w-3.5 accent-[var(--accent)]" />
			<span>Overwrite description</span>
		</label>
	</div>

	{#if errorMsg}
		<p class="rounded-[6px] border border-[var(--danger)]/40 bg-[var(--danger)]/10 px-2.5 py-1.5 text-xs text-[var(--danger)]">
			{errorMsg}
		</p>
	{/if}

	{#if isSearching}
		<div class="flex items-center justify-center gap-2 py-4 text-xs text-[var(--text-2)]">
			<Loader2 class="h-4 w-4 animate-spin" />
			<span>Searching TMDB...</span>
		</div>
	{:else if results.length > 0}
		<div class="max-h-64 divide-y divide-[var(--border)] overflow-y-auto rounded-[6px] border border-[var(--border)]">
			{#each results as item (`${item.mediaType}-${item.id}`)}
				<div class="flex items-start gap-2.5 p-2.5">
					{#if item.posterUrl}
						<img
							src={item.posterUrl}
							alt={item.title}
							loading="lazy"
							class="h-14 w-10 shrink-0 rounded-[4px] border border-[var(--border)] object-cover"
						/>
					{:else}
						<div class="flex h-14 w-10 shrink-0 items-center justify-center rounded-[4px] border border-[var(--border)] bg-[var(--surface)] text-[var(--text-2)]">
							{#if item.mediaType === 'tv'}
								<Tv class="h-4 w-4" />
							{:else}
								<Film class="h-4 w-4" />
							{/if}
						</div>
					{/if}
					<div class="min-w-0 flex-1 space-y-0.5">
						<div class="flex flex-wrap items-center gap-1.5">
							<span class="truncate text-xs font-semibold text-[var(--text)]">{item.title}</span>
							{#if item.year}
								<span class="text-[11px] tabular-nums text-[var(--text-2)]">({item.year})</span>
							{/if}
							<span class="rounded-[4px] border border-[var(--border)] bg-[var(--surface)] px-1 py-0.2 text-[10px] uppercase text-[var(--text-2)]">
								{item.mediaType}
							</span>
						</div>
						{#if item.overview}
							<p class="line-clamp-2 text-[11px] leading-snug text-[var(--text-2)]">{item.overview}</p>
						{/if}
					</div>
					<Button
						type="button"
						size="sm"
						variant="outline"
						class="h-7 shrink-0 px-2.5 text-xs"
						disabled={applyingId !== null}
						onclick={() => applyMatch(item)}
					>
						{#if applyingId === item.id}
							<Loader2 class="h-3 w-3 animate-spin" />
						{:else}
							<Check class="h-3 w-3" />
							Apply
						{/if}
					</Button>
				</div>
			{/each}
		</div>
	{:else if hasSearched}
		<p class="py-3 text-center text-xs text-[var(--text-2)]">No TMDB matches found. Try a shorter query.</p>
	{/if}
</div>
