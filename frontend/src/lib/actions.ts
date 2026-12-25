/**
 * Calls `onLoadMore` when the sentinel element approaches the viewport.
 */
export function infiniteScroll(node: HTMLElement, onLoadMore: () => void) {
	let callback = onLoadMore;
	const observer = new IntersectionObserver(
		(entries) => {
			if (entries[0]?.isIntersecting) {
				callback();
			}
		},
		{ rootMargin: '400px' }
	);
	observer.observe(node);

	return {
		update(nextCallback: () => void) {
			callback = nextCallback;
		},
		destroy() {
			observer.disconnect();
		}
	};
}
