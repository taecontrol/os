import { useQuery } from "@tanstack/react-query";
import { micromark } from "micromark";
import { gfm, gfmHtml } from "micromark-extension-gfm";
import { useMemo } from "react";
import { timeOfDay } from "./format.ts";
import { type AuditEntry, notificationQuery } from "./queries.ts";
import { Brand } from "./shell.tsx";

const markdownOptions = {
  extensions: [gfm(), { disable: { null: ["htmlFlow", "htmlText", "labelStartImage"] } }],
  htmlExtensions: [gfmHtml()],
};

const Details = ({ source }: { source: string }) => {
  const html = useMemo(() => micromark(source, markdownOptions), [source]);
  return html === "" ? null : <div className="prose" dangerouslySetInnerHTML={{ __html: html }} />;
};

export const NotificationContent = ({ entry }: { entry: AuditEntry }) => {
  const { data } = useQuery(notificationQuery(entry.id));
  if (data == null) return null;
  const notDelivered = entry.reason === "NoDevice";
  return (
    <>
      <div className="push" data-undelivered={notDelivered ? "" : undefined}>
        <Brand />
        <div className="push-body">
          <p className="push-top">
            <span className="push-title">{entry.connection.name}</span>
            <span className="push-time">
              {notDelivered ? "Not delivered" : timeOfDay(entry.occurredAt)}
            </span>
          </p>
          <p className="push-message">{data.message}</p>
        </div>
      </div>
      {data.details !== null && <Details source={data.details} />}
    </>
  );
};
