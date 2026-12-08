import { Fragment } from 'react';

export function Breakable({ text }: { text: string }) {
    const pieces = text.split(/(?<=[@.-])/);
    return (
        <>
            {pieces.map((piece, index) => (
                <Fragment key={index}>
                    {index > 0 ? <wbr /> : null}
                    {piece}
                </Fragment>
            ))}
        </>
    );
}
