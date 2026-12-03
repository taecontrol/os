import { Head } from '@inertiajs/react';
import { Footnote, Screen, Title } from '../../components/sheet';

export default function Refused() {
    return (
        <>
            <Head title="Can’t connect" />
            <Screen name="refused" sheet>
                <Title>This app can’t connect to OS</Title>
                <p className="mt-3 text-center text-[15px] leading-[21px] text-balance text-neutral-500 dark:text-neutral-400">
                    OS doesn’t recognize the app that sent you here, or where it wants to send you back. Nothing was
                    connected.
                </p>
                <Footnote>
                    You can close this page. If you expected this to work, ask the person who runs this OS to allow the
                    app.
                </Footnote>
            </Screen>
        </>
    );
}
