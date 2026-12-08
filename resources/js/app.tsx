import '../css/app.css';
import { createInertiaApp, router } from '@inertiajs/react';

const live =
    !import.meta.env.SSR && import.meta.env.VITE_REVERB_APP_KEY
        ? await import('./live').then(({ connectLive }) => connectLive())
        : undefined;

void createInertiaApp({
    serverHead: true,
    live,
    progress: {
        color: '#525252',
        delay: 300,
        showSpinner: false,
    },
});

if (import.meta.env.DEV && typeof document !== 'undefined') {
    document.addEventListener('laravel:restarted', (event) => {
        event.preventDefault();
        router.reload();
    });
}
