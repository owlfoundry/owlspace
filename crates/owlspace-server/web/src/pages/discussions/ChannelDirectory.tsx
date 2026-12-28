import { Link } from "react-router";
import { tagGroups } from "../../api/channel-tags";
import type { Schema } from "../../api/session";
import { Icon, Pill } from "../../components/ui";
import { useLocale } from "../../i18n/provider";

type Summary = Schema<"ChannelSummary">;

export function ChannelDirectory({
  channels,
  base,
}: {
  channels: Summary[];
  base: string;
}) {
  const { t, locale } = useLocale();
  const visible = [
    ...new Map(
      channels
        .filter(({ kind }) => kind === "public" || kind === "private")
        .map((channel) => [channel.id, channel]),
    ).values(),
  ];
  const groups = tagGroups(visible).sort((a, b) =>
    a.tag.name.localeCompare(b.tag.name, locale),
  );
  function grid(items: Summary[]) {
    return (
      <ul className="channel-directory-grid">
        {items.map((channel) => (
          <li key={channel.id}>
            <Link
              to={`${base}/${channel.id}`}
              className="channel-directory-card"
            >
              <span className="channel-card-cue">
                {channel.has_unread_mention ? (
                  <span
                    className="nav-cue"
                    role="img"
                    aria-label={t("common.unreadMention")}
                  >
                    @
                  </span>
                ) : channel.has_unread ? (
                  <span
                    className="discussion-unread"
                    role="img"
                    aria-label={t("common.unread")}
                  />
                ) : null}
              </span>
              <div className="channel-card-content">
                <span className="channel-card-name">
                  {channel.kind === "private" ? (
                    <Icon name="lock" />
                  ) : (
                    <span aria-hidden="true">#</span>
                  )}
                  <strong>
                    <bdi>{channel.name}</bdi>
                  </strong>
                  {channel.archived_at && (
                    <span className="meta">{t("common.archivedSuffix")}</span>
                  )}
                </span>
                {channel.topic && (
                  <span className="channel-card-topic">
                    <bdi>{channel.topic}</bdi>
                  </span>
                )}
                {!!channel.tags?.length && (
                  <span className="channel-card-tags">
                    {channel.tags.map((name) => (
                      <Pill key={name}>
                        <bdi>{name}</bdi>
                      </Pill>
                    ))}
                  </span>
                )}
              </div>
            </Link>
          </li>
        ))}
      </ul>
    );
  }
  return (
    <div className="channel-directory">
      <section aria-label={t("chat.allChannels")}>
        <h2>
          {t("chat.allChannels")} <span className="meta">{visible.length}</span>
        </h2>
        {grid(visible)}
      </section>
      {groups.map(({ tag, channels }) => (
        <details className="channel-directory-group" open key={tag.key}>
          <summary>
            <strong>
              <bdi>{tag.name}</bdi>
            </strong>{" "}
            <span className="meta">{channels.length}</span>
          </summary>
          {grid(channels)}
        </details>
      ))}
    </div>
  );
}
