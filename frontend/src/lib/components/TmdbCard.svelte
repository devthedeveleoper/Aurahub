<script lang="ts">
	import { Star, Clock, ExternalLink, Film, Tv } from 'lucide-svelte';
	import type { TmdbMetadata } from '#lib/types/video';

	let {
		tmdb,
		compact = false
	}: {
		tmdb: TmdbMetadata;
		compact?: boolean;
	} = $props();

	let episodeLabel = $derived.by(() => {
		if (tmdb.mediaType !== 'tv' || tmdb.season == null) return '';
		const se = `S${String(tmdb.season).padStart(2, '0')}`;
		if (tmdb.episode == null) return se;
		const ep = `E${String(tmdb.episode).padStart(2, '0')}`;
		return tmdb.episodeTitle ? `${se}${ep} · ${tmdb.episodeTitle}` : `${se}${ep}`;
	});

	let runtimeLabel = $derived.by(() => {
		if (!tmdb.runtime || tmdb.runtime <= 0) return '';
		const h = Math.floor(tmdb.runtime / 60);
		const m = tmdb.runtime % 60;
		return h > 0 ? `${h}h ${m}m` : `${m}m`;
	});

	let ratingLabel = $derived(
		typeof tmdb.voteAverage === 'number' && tmdb.voteAverage > 0
			? tmdb.voteAverage.toFixed(1)
			: ''
	);
</script>

<section
	aria-label="TMDB details"
	class="rounded-[6px] border border-[var(--border)] bg-[var(--surface)]/50 p-3 sm:p-4"
>
	<div class="flex flex-col gap-3 sm:flex-row sm:items-start sm:gap-4">
		{#if tmdb.posterUrl}
			<img
				src={tmdb.posterUrl}
				alt={tmdb.title}
				loading="lazy"
				class="aspect-[2/3] shrink-0 rounded-[6px] border border-[var(--border)] object-cover {compact
					? 'w-20 sm:w-24'
					: 'w-24 sm:w-28'}"
			/>
		{/if}

		<div class="min-w-0 flex-1 space-y-2">
			<div class="flex flex-wrap items-start justify-between gap-2">
				<div class="min-w-0 space-y-1">
					<div class="flex flex-wrap items-center gap-2">
						<h2 class="text-base font-semibold leading-snug text-[var(--text)]">
							{tmdb.title}
							{#if tmdb.year}
								<span class="font-normal tabular-nums text-[var(--text-2)]">({tmdb.year})</span>
							{/if}
						</h2>
						<span class="inline-flex items-center gap-1 rounded-[6px] border border-[var(--border)] bg-[var(--bg)] px-1.5 py-0.5 text-xs font-medium text-[var(--text-2)]">
							{#if tmdb.mediaType === 'tv'}
								<Tv class="h-3 w-3" />
								TV
							{:else}
								<Film class="h-3 w-3" />
								Movie
							{/if}
						</span>
					</div>

					<div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs tabular-nums text-[var(--text-2)]">
						{#if episodeLabel}
							<span class="font-medium text-[var(--text)]">{episodeLabel}</span>
						{/if}
						{#if ratingLabel}
							<span class="inline-flex items-center gap-1 text-[var(--text)]">
								<Star class="h-3.5 w-3.5 fill-current text-[var(--accent)]" />
								{ratingLabel}
							</span>
						{/if}
						{#if runtimeLabel}
							<span class="inline-flex items-center gap-1">
								<Clock class="h-3 w-3" />
								{runtimeLabel}
							</span>
						{/if}
						{#if tmdb.genres && tmdb.genres.length > 0}
							<span>{tmdb.genres.slice(0, 4).join(' · ')}</span>
						{/if}
					</div>
				</div>

				{#if tmdb.url}
					<a
						href={tmdb.url}
						target="_blank"
						rel="noopener noreferrer"
						class="inline-flex shrink-0 items-center gap-1 rounded-[6px] border border-[var(--border)] bg-[var(--bg)] px-2 py-1 text-xs font-medium text-[var(--text-2)] transition-colors hover:text-[var(--text)]"
					>
						<span>TMDB</span>
						<ExternalLink class="h-3 w-3" />
					</a>
				{/if}
			</div>

			{#if tmdb.overview}
				<p class="text-xs leading-relaxed text-[var(--text-2)] sm:text-sm {compact ? 'line-clamp-3' : 'line-clamp-4'}">
					{tmdb.overview}
				</p>
			{/if}

			{#if !compact && tmdb.cast && tmdb.cast.length > 0}
				<div class="flex flex-wrap items-center gap-1.5 pt-0.5">
					<span class="text-xs font-medium text-[var(--text-2)]">Cast:</span>
					{#each tmdb.cast.slice(0, 6) as member (member.id ?? member.name)}
						<span
							class="rounded-[6px] border border-[var(--border)] bg-[var(--bg)] px-2 py-0.5 text-xs text-[var(--text)]"
							title={member.character ? `${member.name} as ${member.character}` : member.name}
						>
							{member.name}
						</span>
					{/each}
				</div>
			{/if}

			<p class="text-[11px] text-[var(--text-2)]">
				Metadata provided by TMDB.
			</p>
		</div>
	</div>
</section>
