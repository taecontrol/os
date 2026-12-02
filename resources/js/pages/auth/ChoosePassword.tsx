import { Head, useForm, usePage } from '@inertiajs/react';
import { useRef, useState, type FormEvent } from 'react';
import { screenChange } from '../../components/motion';
import {
    Glide,
    Group,
    LengthCount,
    PasswordRow,
    PrimaryButton,
    ReadOnlyEmailRow,
    Screen,
    SheetForm,
    Title,
    focusField,
} from '../../components/sheet';

interface Props {
    email: string;
    minLength: number;
    maxLength: number;
}

export default function ChoosePassword({ email, minLength, maxLength }: Props) {
    const passwordRules = `minlength: ${minLength}; maxlength: ${maxLength};`;
    const { url } = usePage();
    const form = useForm({ password: '', password_confirmation: '' });
    const [visible, setVisible] = useState(false);
    const element = useRef<HTMLFormElement>(null);

    function submit(event: FormEvent<HTMLFormElement>) {
        event.preventDefault();
        if (form.processing) return;
        form.post(url, {
            viewTransition: screenChange('enter'),
            onError: (errors) => {
                focusField(element.current, errors.password ? 'password' : 'password_confirmation');
            },
        });
    }

    return (
        <>
            <Head title="Choose a password" />
            <Screen name="choose-password" sheet>
                <Title>Choose a password</Title>
                <SheetForm
                    ref={element}
                    method="post"
                    action={url}
                    onSubmit={submit}
                    className="mt-6 short:mt-4"
                    aria-busy={form.processing || undefined}
                >
                    <Group>
                        <ReadOnlyEmailRow email={email} />
                    </Group>
                    <Group className="mt-4">
                        <PasswordRow
                            name="password"
                            label="New password"
                            autoComplete="new-password"
                            enterKeyHint={form.data.password_confirmation ? 'go' : 'next'}
                            passwordRules={passwordRules}
                            hint={`${minLength} to ${maxLength} characters.`}
                            hintAside={
                                <LengthCount
                                    length={Array.from(form.data.password).length}
                                    minimum={minLength}
                                    maximum={maxLength}
                                />
                            }
                            invalid={form.errors.password}
                            value={form.data.password}
                            readOnly={form.processing}
                            visible={visible}
                            onVisibleChange={setVisible}
                            toggleLabel="Show passwords"
                            onValueChange={(value) => {
                                form.setData('password', value);
                                form.clearErrors('password', 'password_confirmation');
                            }}
                        />
                        <PasswordRow
                            name="password_confirmation"
                            label="Confirm password"
                            autoComplete="new-password"
                            enterKeyHint="go"
                            passwordRules={passwordRules}
                            invalid={form.errors.password_confirmation}
                            value={form.data.password_confirmation}
                            readOnly={form.processing}
                            visible={visible}
                            onVisibleChange={setVisible}
                            toggleLabel="Show passwords"
                            onValueChange={(value) => {
                                form.setData('password_confirmation', value);
                                form.clearErrors('password_confirmation');
                            }}
                        />
                    </Group>
                    <Glide>
                        <PrimaryButton busy={form.processing} busyLabel="Saving…">
                            Save and sign in
                        </PrimaryButton>
                    </Glide>
                </SheetForm>
            </Screen>
        </>
    );
}
