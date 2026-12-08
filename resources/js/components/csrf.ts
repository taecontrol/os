const csrfErrorHeader = 'x-csrf-error';
const tokenMismatch = 'token-mismatch';
const signedOut = 401;

type Answer =
    | Pick<XMLHttpRequest, 'status' | 'getResponseHeader'>
    | Pick<Response, 'status' | 'headers'>
    | { status: number; headers: Record<string, string> };

export function xsrfToken() {
    const cookie = document.cookie.split('; ').find((entry) => entry.startsWith('XSRF-TOKEN='));
    return cookie ? decodeURIComponent(cookie.slice('XSRF-TOKEN='.length)) : '';
}

function csrfError(answer: Answer) {
    if ('getResponseHeader' in answer) return answer.getResponseHeader(csrfErrorHeader);
    if (answer.headers instanceof Headers) return answer.headers.get(csrfErrorHeader);
    return answer.headers[csrfErrorHeader];
}

export function tokenRefused(answer: Answer) {
    return csrfError(answer) === tokenMismatch;
}

export function sessionRefused(answer: Answer) {
    return answer.status === signedOut || tokenRefused(answer);
}
