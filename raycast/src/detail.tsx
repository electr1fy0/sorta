import { Color, Icon, Image, List } from "@raycast/api";
import { usePromise } from "@raycast/utils";
import { ReactNode } from "react";
import { useLook } from "./look";
import { Change, Part, Preview, Rule, sorta, undoing } from "./sorta";
import {
  Names,
  allAsked,
  asks,
  called,
  count,
  cutPath,
  does,
  full,
  goal,
  groups,
  meant,
  name,
  parent,
  plain,
  short,
  weight,
} from "./words";

const { Metadata } = List.Item.Detail;

/** The same thing has the same color everywhere: where files are, which ones, and where they go. */
export const PLACE = Color.Blue;
export const WHICH = Color.Purple;
export const GOAL = Color.Green;

type Tag = { text: string; color?: Color; icon?: Image.ImageLike };

function Tags({ title, tags }: { title: string; tags: Tag[] }) {
  return (
    <Metadata.TagList title={title}>
      {tags.map((tag) => (
        <Metadata.TagList.Item key={tag.text} {...tag} />
      ))}
    </Metadata.TagList>
  );
}

/** A place that files go to. The folder itself comes first and what it is in after it, so that both can be read. */
function To({ to }: { to: string }) {
  const isTrash = to === "Trash";
  const isFolder = !isTrash && to !== "New name" && !to.startsWith("Tag ");
  const inside = isFolder ? parent(to) : undefined;
  const icon = isTrash ? Icon.Trash : isFolder ? Icon.Folder : Icon.Pencil;
  return (
    <>
      <Tags title="To" tags={[{ text: isFolder ? name(to) : to, color: isTrash ? Color.Red : GOAL, icon }]} />
      {inside && <Metadata.Label title="Which is in" icon={Icon.Folder} text={cutPath(inside, 44)} />}
    </>
  );
}

/** How the typed words were read, one line for each part. */
export function Understood({ parts, names }: { parts: Part[]; names: Names }) {
  const colors = { place: PLACE, files: WHICH, action: GOAL };
  return (
    <>
      {parts.length > 0 && !parts.some((part) => part.kind === "place") && (
        <Tags title="Look in" tags={[{ text: "All folders", color: PLACE, icon: Icon.Folder }]} />
      )}
      {parts.map((part) => {
        const { title, text, isFolder } = meant(part, names);
        const icon = isFolder ? Icon.Folder : undefined;
        const color = text === "Move to Trash" ? Color.Red : colors[part.kind];
        return <Tags key={`${title} ${text}`} title={title} tags={[{ text: cutPath(text, 44), color, icon }]} />;
      })}
    </>
  );
}

/** A few words, with what Sorta understood below them. */
export function Words({ markdown, children }: { markdown: string; children?: ReactNode }) {
  return <List.Item.Detail markdown={markdown} metadata={children && <Metadata>{children}</Metadata>} />;
}

/** All that would happen: how the words were read, or how many files each rule takes where. */
export function Summary(props: { title: string; previews: Preview[]; parts: Part[]; names: Names; back: boolean }) {
  const { title, previews, parts, names, back } = props;
  const all = previews.flatMap((preview) => groups(preview, names));
  return (
    <Words markdown={`## ${plain(title)}\n\nNothing has moved yet. Go down the list to see each file.`}>
      <Understood parts={parts} names={names} />
      {parts.length === 0 &&
        all.map(({ key, to, from, rule, changes }) => (
          <Tags
            key={key}
            title={rule ? rule.title : back ? `From ${cutPath(from, 24)}` : from}
            tags={[
              { text: count(changes.length), color: WHICH },
              { text: cutPath(to, 28), color: to === "Trash" ? Color.Red : GOAL, icon: Icon.ArrowRight },
            ]}
          />
        ))}
    </Words>
  );
}

/** What a file looks like, and its name if that is too long for the list. */
function seen(path: string, look?: string): string {
  const title = `**${plain(name(path))}**`;
  if (!look) {
    return title;
  }
  return name(path).length > 26 ? `${look}\n\n${title}` : look;
}

/** What a file looks like, where it is, where it goes, and why. */
export function FileDetail(props: {
  change: Change;
  root: string;
  rule?: Rule;
  parts: Part[];
  names: Names;
  /** Why it stays, if it does. */
  stays?: string;
}) {
  const { change, root, rule, parts, names, stays } = props;
  const path = full(root, change.from);
  const { look, isLoading } = useLook(path);
  const isRenamed = change.kind !== "trash" && name(change.from) !== name(change.to);
  const why = rule
    ? asks(rule)
    : parts.filter((part) => part.kind === "files").map((part) => `${part.what} ${part.value}`.trim());
  return (
    <List.Item.Detail
      isLoading={isLoading}
      markdown={seen(path, look)}
      metadata={
        <Metadata>
          <Tags
            title="From"
            tags={[{ text: cutPath(called(parent(path) ?? root, names), 44), color: PLACE, icon: Icon.Folder }]}
          />
          {stays ? (
            <Tags title="To" tags={[{ text: stays, color: Color.Orange, icon: Icon.MinusCircle }]} />
          ) : (
            <To to={goal(change, root, names)} />
          )}
          {isRenamed && !stays && <Metadata.Label title="New name" text={name(change.to)} />}
          {rule && <Metadata.Label title="Rule" text={rule.title} />}
          {why.length > 0 && <Tags title="Because" tags={why.map((text) => ({ text, color: WHICH }))} />}
          {rule?.any === true && <Metadata.Label title="" text="One of these is enough" />}
          {typeof rule?.run === "string" && <Metadata.Label title="Also runs" icon={Icon.Terminal} text={rule.run} />}
          {!change.folder && <Metadata.Label title="Size" text={weight(change.size)} />}
        </Metadata>
      }
    />
  );
}

/** A file that was found or that stays, with no place to go. */
export function Found({ path, size, why, names }: { path: string; size?: number; why?: string; names: Names }) {
  const { look, isLoading } = useLook(path);
  return (
    <List.Item.Detail
      isLoading={isLoading}
      markdown={seen(path, look)}
      metadata={
        <Metadata>
          <Tags title="In" tags={[{ text: called(parent(path) ?? "", names), color: PLACE, icon: Icon.Folder }]} />
          {why && <Metadata.Label title="Stays because" text={why} />}
          {size !== undefined && <Metadata.Label title="Size" text={weight(size)} />}
        </Metadata>
      }
    />
  );
}

/** A folder with its rules: what each one asks and where it puts files. */
export function FolderDetail({ path, automatic, names }: { path: string; automatic: boolean; names: Names }) {
  const { data, isLoading } = usePromise((path: string) => sorta<{ rules: Rule[] }>(["rules", "--in", path]), [path], {
    onError: () => {},
  });
  const rules = data?.rules.filter((rule) => !rule.off) ?? [];
  const none = data && !rules.length ? "\n\nIt has no rules yet. Rules are made in Sorta." : "";
  return (
    <List.Item.Detail
      isLoading={isLoading}
      markdown={`## ${plain(name(path))}\n\n${plain(short(path, names.home))}${none}`}
      metadata={
        <Metadata>
          <Tags
            title="New files"
            tags={[
              automatic
                ? { text: "Sorted automatically", color: Color.Green, icon: Icon.Eye }
                : { text: "Stay until you sort", color: Color.SecondaryText },
            ]}
          />
          {rules.length > 0 && <Metadata.Separator />}
          {rules.map((rule) => (
            <Tags
              key={rule.number}
              title={rule.title}
              tags={[
                { text: allAsked(rule), color: WHICH },
                {
                  text: cutPath(does(rule, path, names), 28),
                  color: rule.trash ? Color.Red : GOAL,
                  icon: Icon.ArrowRight,
                },
              ]}
            />
          ))}
        </Metadata>
      }
    />
  );
}

/** What undoing a change would put back. */
export function PastDetail({ title, ids, names }: { title: string; ids: string[]; names: Names }) {
  const { data, isLoading } = usePromise(undoing, [ids], { onError: () => {} });
  const files = data?.flatMap((preview) => preview.changes) ?? [];
  const list = files.slice(0, 6).map((change) => `- ${plain(name(change.from))}`);
  const more = files.length > 6 ? [`- and ${count(files.length - 6)} more`] : [];
  return (
    <List.Item.Detail
      isLoading={isLoading}
      markdown={[`## Undo “${plain(title)}”`, "", ...list, ...more].join("\n")}
      metadata={
        <Metadata>
          {data
            ?.flatMap((preview) => groups(preview, names))
            .map(({ key, from, to, changes }) => (
              <Tags
                key={key}
                title={`From ${cutPath(from, 24)}`}
                tags={[
                  { text: count(changes.length), color: WHICH },
                  { text: cutPath(to, 28), color: GOAL, icon: Icon.ArrowRight },
                ]}
              />
            ))}
        </Metadata>
      }
    />
  );
}
