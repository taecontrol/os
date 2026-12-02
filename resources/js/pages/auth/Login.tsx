import { Head, useForm } from '@inertiajs/react';
import { useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { screenChange, useSecondsLeft } from '../../components/motion';
import {
    Footnote,
    FormError,
    Glide,
    Group,
    PasswordRow,
    PrimaryButton,
    Screen,
    SheetForm,
    TextRow,
    Title,
    focusField,
} from '../../components/sheet';

function throttledMessage(seconds: number) {
    return `Too many attempts. Try again in ${seconds} ${seconds === 1 ? 'second' : 'seconds'}.`;
}

export default function Login() {
    const form = useForm({ email: '', password: '' });
    const errors: Partial<Record<string, string>> = form.errors;
    const [throttledUntil, setThrottledUntil] = useState<number | null>(null);
    const secondsLeft = useSecondsLeft(throttledUntil);
    const element = useRef<HTMLFormElement>(null);
    const errorId = useId();
    const throttled = secondsLeft > 0 && errors.throttle !== undefined;
    const rejected = !throttled && errors.credentials !== undefined;

    useEffect(() => {
        if (window.matchMedia('(pointer: fine)').matches) focusField(element.current, 'email');
    }, []);

    function submit(event: FormEvent<HTMLFormElement>) {
        event.preventDefault();
        if (form.processing || throttled) return;
        form.post('/login', {
            viewTransition: screenChange('enter'),
            onStart: () => form.clearErrors(),
            onFlash: (flash) => {
                const seconds = flash.retryAfter;
                setThrottledUntil(typeof seconds === 'number' ? Date.now() + seconds * 1000 : null);
            },
            onError: () => {
                form.reset('password');
                focusField(element.current, 'password');
            },
        });
    }

    const describedBy = rejected || throttled ? errorId : undefined;

    return (
        <>
            <Head title="Sign in" />
            <Screen name="login" sheet>
                <Title>Sign in to OS</Title>
                <SheetForm
                    ref={element}
                    method="post"
                    action="/login"
                    onSubmit={submit}
                    className="mt-6 short:mt-4"
                    aria-busy={form.processing || undefined}
                >
                    <Group invalid={rejected}>
                        <TextRow
                            name="email"
                            label="Email"
                            type="email"
                            inputMode="email"
                            autoComplete="username"
                            autoCapitalize="none"
                            autoCorrect="off"
                            spellCheck={false}
                            enterKeyHint={form.data.password ? 'go' : 'next'}
                            value={form.data.email}
                            readOnly={form.processing}
                            invalid={errors.email}
                            flagged={rejected}
                            describedBy={describedBy}
                            onValueChange={(value: string) => form.setData('email', value)}
                        />
                        <PasswordRow
                            name="password"
                            label="Password"
                            autoComplete="current-password"
                            enterKeyHint="go"
                            value={form.data.password}
                            readOnly={form.processing}
                            invalid={errors.password}
                            flagged={rejected}
                            describedBy={describedBy}
                            onValueChange={(value) => form.setData('password', value)}
                        />
                    </Group>
                    {throttled ? (
                        <FormError id={errorId} announcement={errors.throttle}>
                            {throttledMessage(secondsLeft)}
                        </FormError>
                    ) : rejected ? (
                        <FormError id={errorId}>{errors.credentials}</FormError>
                    ) : null}
                    <Glide>
                        <PrimaryButton busy={form.processing} busyLabel="Signing in…" waiting={throttled}>
                            Sign in
                        </PrimaryButton>
                    </Glide>
                </SheetForm>
                <Glide>
                    <Footnote>Forgot your password? Ask the person who runs this OS for a new link.</Footnote>
                </Glide>
            </Screen>
        </>
    );
}
