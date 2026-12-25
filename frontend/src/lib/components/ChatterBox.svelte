<script lang="ts">
	import { MessageSquare, Loader2, Trash2 } from 'lucide-svelte';
	import { Button } from '#lib/components/ui/button';
	import { Input } from '#lib/components/ui/input';
	import { Skeleton } from '#lib/components/ui/skeleton';
	import { fetchApi } from '#lib/postbox';
	import { resolveAvatar } from '#lib/avatar';
	import { getResident } from '#lib/resident.svelte';
	import { createQuery, createMutation, useQueryClient } from '@tanstack/svelte-query';

	const userState = getResident();

	let {
		videoId = '',
		resolvedVideoId = '',
		uploaderUsername = '',
		uploaderId = '',
		streamedComments = null
	}: {
		videoId?: string;
		resolvedVideoId?: string;
		uploaderUsername?: string;
		uploaderId?: string;
		streamedComments?: Promise<any[]> | null;
	} = $props();

	const queryClient = useQueryClient();
	let newCommentText = $state('');
	let consumedStreamedId = '';

	let activeVideoId = $derived(resolvedVideoId || videoId);

	const commentsQuery = createQuery(
		() => ({
			queryKey: ['comments', activeVideoId],
			queryFn: async () => {
				if (streamedComments && consumedStreamedId !== activeVideoId) {
					consumedStreamedId = activeVideoId;
					return await streamedComments;
				}
				const res = await fetchApi(`/comments/${activeVideoId}`);
				return res.comments || res.data || [];
			}
		}),
		() => queryClient
	);

	const commentMutation = createMutation(
		() => ({
			mutationFn: async (content: string) => {
				return await fetchApi('/comments', {
					method: 'POST',
					body: JSON.stringify({ videoId: activeVideoId, content, text: content })
				});
			},
			onMutate: async (content: string) => {
				await queryClient.cancelQueries({ queryKey: ['comments', activeVideoId] });
				const previous = queryClient.getQueryData(['comments', activeVideoId]);
				const prevText = newCommentText;
				const tempComment = {
					id: `temp-${Date.now()}`,
					content,
					text: content,
					createdAt: new Date().toISOString(),
					authorId: userState.user?.id,
					user: {
						id: userState.user?.id,
						username: userState.user?.username,
						avatar: userState.user?.avatar
					}
				};
				newCommentText = '';
				queryClient.setQueryData(['comments', activeVideoId], (old: any) => [
					tempComment,
					...(Array.isArray(old) ? old : [])
				]);
				return { previous, prevText };
			},
			onError: (_err, _vars, context: any) => {
				if (context?.previous !== undefined) {
					queryClient.setQueryData(['comments', activeVideoId], context.previous);
				}
				if (context?.prevText) newCommentText = context.prevText;
			},
			onSettled: () => {
				queryClient.invalidateQueries({ queryKey: ['comments', activeVideoId] });
				if (videoId !== activeVideoId) {
					queryClient.invalidateQueries({ queryKey: ['comments', videoId] });
				}
			}
		}),
		() => queryClient
	);

	const deleteCommentMutation = createMutation(
		() => ({
			mutationFn: async (commentId: string) => {
				return await fetchApi(`/comments/${commentId}`, {
					method: 'DELETE'
				});
			},
			onMutate: async (commentId: string) => {
				await queryClient.cancelQueries({ queryKey: ['comments', activeVideoId] });
				const previous = queryClient.getQueryData(['comments', activeVideoId]);
				queryClient.setQueryData(['comments', activeVideoId], (old: any) =>
					Array.isArray(old)
						? old.filter((c: any) => (c.id || c._id) !== commentId)
						: old
				);
				return { previous };
			},
			onError: (_err, _vars, context: any) => {
				if (context?.previous !== undefined) {
					queryClient.setQueryData(['comments', activeVideoId], context.previous);
				}
			},
			onSettled: () => {
				queryClient.invalidateQueries({ queryKey: ['comments', activeVideoId] });
				if (videoId !== activeVideoId) {
					queryClient.invalidateQueries({ queryKey: ['comments', videoId] });
				}
			}
		}),
		() => queryClient
	);

	function handleDeleteComment(commentId: string) {
		if (!confirm('Are you sure you want to delete this comment?')) return;
		deleteCommentMutation.mutate(commentId);
	}

	function handleCommentSubmit() {
		if (!newCommentText.trim() || !userState.user) return;
		commentMutation.mutate(newCommentText.trim());
	}

	function canDeleteComment(comment: any): boolean {
		if (!userState.user) return false;
		const uid = userState.user.id;
		const uname = userState.user.username;
		const authorId =
			comment.authorId ||
			comment.author?.id ||
			comment.user?.id ||
			comment.author?._id ||
			comment.user?._id;
		const authorName = comment.author?.username || comment.user?.username;
		return (
			uid === authorId ||
			uname === authorName ||
			uid === uploaderId ||
			(!!uploaderUsername && uname === uploaderUsername)
		);
	}

	function formatTimeAgo(dateString: string) {
		const date = new Date(dateString);
		const seconds = Math.floor((new Date().getTime() - date.getTime()) / 1000);
		let interval = seconds / 31536000;
		if (interval > 1) return Math.floor(interval) + ' years ago';
		interval = seconds / 2592000;
		if (interval > 1) return Math.floor(interval) + ' months ago';
		interval = seconds / 86400;
		if (interval > 1) return Math.floor(interval) + ' days ago';
		interval = seconds / 3600;
		if (interval > 1) return Math.floor(interval) + ' hours ago';
		interval = seconds / 60;
		if (interval > 1) return Math.floor(interval) + ' minutes ago';
		return Math.floor(seconds) + ' seconds ago';
	}
</script>

<section class="mt-6 border-t border-[var(--border)] pt-5" aria-label="Comments">
	<div class="mb-4 flex items-center gap-2">
		<h2 class="text-base font-semibold text-[var(--text)]">Comments</h2>
		<span class="text-xs tabular-nums text-[var(--text-2)]">{commentsQuery.data?.length || 0}</span>
	</div>

	<!-- Post comment box -->
	<form
		onsubmit={(e) => {
			e.preventDefault();
			handleCommentSubmit();
		}}
		class="mb-5 flex items-start gap-3"
	>
		<img
			src={resolveAvatar(userState.user?.avatar, userState.user?.username || 'Guest')}
			alt="Your avatar"
			class="mt-0.5 h-7 w-7 shrink-0 rounded-full border border-[var(--border)] object-cover"
		/>
		<div class="min-w-0 flex-1 space-y-2">
			<Input
				type="text"
				bind:value={newCommentText}
				placeholder={userState.user ? 'Add a comment' : 'Sign in to comment'}
				disabled={!userState.user || commentMutation.isPending}
				aria-label="Add a comment"
			/>
			{#if newCommentText.length > 0}
				<div class="flex justify-end gap-2">
					<Button variant="ghost" size="sm" onclick={() => (newCommentText = '')}>Cancel</Button>
					<Button type="submit" size="sm" disabled={commentMutation.isPending}>
						{#if commentMutation.isPending}
							<Loader2 class="h-3.5 w-3.5 animate-spin" />
						{/if}
						Post
					</Button>
				</div>
			{/if}
		</div>
	</form>

	<!-- Comments list -->
	<div class="divide-y divide-[var(--border)]">
		{#if commentsQuery.isPending}
			{#each Array(3) as _}
				<div class="flex gap-3 py-3">
					<Skeleton class="h-7 w-7 shrink-0 rounded-full" />
					<div class="flex-1 space-y-1.5">
						<Skeleton class="h-3 w-32" />
						<Skeleton class="h-3.5 w-3/4" />
					</div>
				</div>
			{/each}
		{:else if commentsQuery.data && commentsQuery.data.length === 0}
			<p class="py-4 text-sm text-[var(--text-2)]">No comments yet.</p>
		{:else if commentsQuery.data}
			{#each commentsQuery.data as comment (comment.id || comment._id)}
				{@const isUploader = (comment.user?.username || comment.author?.username) === uploaderUsername}
				<div class="group flex items-start gap-3 py-3">
					<img
						src={resolveAvatar(
							comment.user?.avatar || comment.author?.avatar,
							comment.user?.username || comment.author?.username || 'user'
						)}
						alt={comment.user?.username || comment.author?.username || 'User'}
						class="mt-0.5 h-7 w-7 shrink-0 rounded-full border border-[var(--border)] object-cover"
					/>
					<div class="min-w-0 flex-1 space-y-0.5">
						<div class="flex items-center justify-between gap-2">
							<div class="flex flex-wrap items-center gap-2 text-xs">
								<span class="font-semibold text-[var(--text)]">
									{comment.user?.username || comment.author?.username || 'User'}
								</span>
								{#if isUploader}
									<span class="rounded-[6px] border border-[var(--border)] bg-[var(--surface)] px-1.5 py-0.5 text-xs font-medium text-[var(--text-2)]">
										Creator
									</span>
								{/if}
								<span class="tabular-nums text-[var(--text-2)]">
									{formatTimeAgo(comment.createdAt || comment.created_at)}
								</span>
							</div>
							{#if canDeleteComment(comment)}
								<button
									type="button"
									onclick={() => handleDeleteComment(comment.id || comment._id)}
									disabled={deleteCommentMutation.isPending}
									class="cursor-pointer rounded-[6px] p-1 text-[var(--text-2)] opacity-0 transition-opacity duration-150 group-hover:opacity-100 focus-visible:opacity-100 [@media(hover:none)]:opacity-100 hover:bg-[var(--surface)] hover:text-[var(--danger)]"
									title="Delete comment"
									aria-label="Delete comment"
								>
									<Trash2 class="h-3.5 w-3.5" />
								</button>
							{/if}
						</div>
						<p class="whitespace-pre-line text-sm leading-relaxed text-[var(--text)] break-words">
							{comment.content || comment.text}
						</p>
					</div>
				</div>
			{/each}
		{/if}
	</div>
</section>
