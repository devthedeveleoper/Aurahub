const apiUrl = process.env.PUBLIC_API_URL;

export default {
	worker: {
		name: 'frontend',
		compatibilityDate: '2026-12-25',
		previewUrls: false,
		env: {
			ASSETS: { type: 'assets' },
			...(apiUrl
				? {
						PUBLIC_API_URL: {
							type: 'text',
							value: apiUrl
						}
					}
				: {})
		}
	}
};
