import { socketId } from '@inertiajs/react';
import { echo as liveTransport } from '@inertiajs/react/echo';
import { configureEcho, echo } from '@laravel/echo-react';
import { xsrfToken } from './components/csrf';

export function connectLive() {
    configureEcho({
        broadcaster: 'reverb',
        namespace: false,
        channelAuthorization: {
            endpoint: '/broadcasting/auth',
            transport: 'ajax',
            headersProvider: () => ({ 'X-XSRF-TOKEN': xsrfToken() }),
        },
    });
    socketId.resolveUsing(() => echo().socketId() ?? null);
    return liveTransport();
}
