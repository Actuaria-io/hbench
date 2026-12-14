// Every link that is out, in one place, each with the button that takes it down.
import { useState } from "react";
import { Link } from "react-router";
import { send, useApi } from "../../lib/api";
import * as fmt from "../../lib/fmt";
import { useTitle } from "../../shell";
import * as Icon from "../../ui/icons";
import { CopyButton, Empty, ErrorBox, PageHead, SkeletonRows } from "../../ui/kit";
import { useToast } from "../../ui/overlay";
import { endsWhen, type SharedLink } from "./share-view";
import { shareHref } from "./util";
import "./share.css";

interface Listed {
  links: SharedLink[];
}

const PATH = "/api/share/links";
const key = (l: SharedLink) => `${l.kind}:${l.id}`;
const pathOf = (l: SharedLink) => `${PATH}/${l.kind}/${encodeURIComponent(l.id)}`;

export default function SharedLinks() {
  useTitle("Shared links");
  // A public link can end by itself (cloudflared stops), so the list is read again now and then.
  const loaded = useApi<Listed>(PATH, { poll: 10_000 });
  // What a revoke answered, shown until the list is next read.
  const [answered, setAnswered] = useState<{ after: Listed | undefined; list: Listed }>();
  const [busy, setBusy] = useState<string>();
  const [failed, setFailed] = useState<{ link: SharedLink; error: Error }>();
  const toast = useToast();
  const shown = (answered && answered.after === loaded.data ? answered.list : loaded.data)?.links;

  const revoke = async (link: SharedLink, forget = false) => {
    setBusy(key(link));
    setFailed(undefined);
    try {
      const list = await send<Listed>("DELETE", pathOf(link) + (forget ? "/record" : ""));
      setAnswered({ after: loaded.data, list });
      loaded.reload();
      toast({ text: forget ? `Removed ${link.job} from the list` : `Revoked the link to ${link.job}` });
    } catch (e) {
      setFailed({ link, error: e as Error });
    } finally {
      setBusy(undefined);
    }
  };

  return (
    <div className="page">
      <PageHead title="Shared links" meta={shown && <span className="num">{shown.length === 1 ? "1 link is out" : `${shown.length} links are out`}</span>} />
      {loaded.error && !shown ? (
        <ErrorBox error={loaded.error} title="Sharing isn't available" onRetry={loaded.reload} />
      ) : !shown ? (
        <SkeletonRows rows={3} />
      ) : !shown.length ? (
        <Empty title="Nothing is shared">A finished job's Share button makes a link to its report. Every link made here is listed on this page until it is revoked.</Empty>
      ) : (
        <>
          <p className="muted shared__lead">Anyone with one of these links can open that job's report. Revoke takes the link down at once; a revoked link can't be brought back, only made again as a new one.</p>
          {failed && (
            <div className="shared__failed">
              <ErrorBox error={failed.error} title={`Couldn't revoke the link to ${failed.link.job}`} />
              {failed.link.kind === "orca" && (
                <button className="btn btn--sm" disabled={!!busy} onClick={() => revoke(failed.link, true)}>
                  Remove it from this list
                </button>
              )}
            </div>
          )}
          <div className="table-wrap">
            <table className="table shared">
              <thead>
                <tr>
                  <th>Report</th>
                  <th>Shared as</th>
                  <th>Link</th>
                  <th>Shared</th>
                  <th>Ends</th>
                  <th aria-label="Actions" />
                </tr>
              </thead>
              <tbody>
                {shown.map((l) => (
                  <tr key={key(l)}>
                    <td>
                      {l.here ? (
                        <Link className="link" to={shareHref(l.job)}>
                          {l.job}
                        </Link>
                      ) : (
                        <span title={l.folder ? `Shared from ${l.folder}, which is not the folder open now` : "Its job is not in the folder open now"}>
                          {l.job} <span className="faint">· not in this folder</span>
                        </span>
                      )}
                    </td>
                    <td>{l.kind === "tunnel" ? "Public link" : "Orca artifact"}</td>
                    <td>
                      <span className="shared__url">
                        <a className="link mono trunc" href={l.url} target="_blank" rel="noreferrer" title={l.url}>
                          {l.url.replace(/^https:\/\//, "")}
                        </a>
                        <CopyButton text={l.url} label="Copy link" />
                      </span>
                    </td>
                    <td title={fmt.dateTime(l.shared_at)}>{fmt.ago(l.shared_at)}</td>
                    <td>{l.expired ? <span className="chip">expired</span> : endsWhen(l)}</td>
                    <td data-align="right">
                      <button className="btn btn--sm btn--danger" disabled={!!busy} onClick={() => revoke(l)}>
                        {busy === key(l) ? <span className="spinner" /> : <Icon.Close size={13} />} {l.expired ? "Remove" : "Revoke"}
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
    </div>
  );
}
