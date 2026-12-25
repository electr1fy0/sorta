import { Action, ActionPanel, Color, Icon, Keyboard, List } from "@raycast/api";
import { usePromise } from "@raycast/utils";
import { homedir } from "node:os";
import { useRef, useState } from "react";
import { Home } from "./home";
import { Done, Files, Finished } from "./preview";
import { Found, Understood, Words } from "./detail";
import { Past, Said, Watched, sorta } from "./sorta";
import { Trouble } from "./trouble";
import { Names, count, full, name, place, plain } from "./words";

const EXAMPLES = ["PDFs in Downloads to Work", "screenshots older than a month to Trash"];

export default function Command() {
  const [text, setText] = useState("");
  const [done, setDone] = useState<Done>();
  const [selected, setSelected] = useState<string>();
  const abortable = useRef<AbortController>(null);
  const words = text.trim();
  const start = usePromise(
    async () => {
      const [watched, past] = await Promise.all([sorta<Watched>(["watch"]), sorta<Past[]>(["history"])]);
      return { watched, past };
    },
    [],
    { onError: () => {} },
  );
  const answer = usePromise(
    async (words: string) => ({ words, said: await sorta<Said>(["say", "--", words], abortable.current?.signal) }),
    [words],
    // What went wrong is said in the list.
    { abortable, execute: words !== "", onError: () => {} },
  );
  // Until the answer for these words is there, Return does nothing.
  const ready = !answer.isLoading && answer.data?.words === words;
  const again = () => {
    start.revalidate();
    if (words) {
      answer.revalidate();
    }
  };
  const type = (text: string) => {
    if (text) {
      setDone(undefined);
    }
    setText(text);
  };
  const finish = (done: Done) => {
    setDone(done);
    setText("");
    start.revalidate();
  };
  const startOver = () => {
    setDone(undefined);
    start.revalidate();
  };
  const names = { home: homedir(), folders: start.data?.watched.folders.map((folder) => folder.path) ?? [] };
  const error = words ? !answer.isLoading && answer.error : start.error;

  return (
    <List
      searchText={text}
      onSearchTextChange={type}
      searchBarPlaceholder={`Type what goes where: ${EXAMPLES[0]}`}
      isLoading={words ? answer.isLoading : start.isLoading}
      throttle
      isShowingDetail={!error}
      onSelectionChange={(id) => setSelected(id ?? undefined)}
    >
      {done ? (
        <Finished done={done} names={names} again={startOver} />
      ) : error ? (
        <Trouble error={error} again={again} />
      ) : words ? (
        answer.data && (
          <Answer
            key={answer.data.words}
            words={answer.data.words}
            said={answer.data.said}
            ready={ready}
            names={names}
            selected={selected}
            onType={setText}
            onDone={finish}
          />
        )
      ) : (
        <Home
          watched={start.data?.watched}
          past={start.data?.past ?? []}
          names={names}
          selected={selected}
          again={again}
        />
      )}
    </List>
  );
}

function Answer(props: {
  words: string;
  said: Said;
  ready: boolean;
  names: Names;
  selected?: string;
  onType: (text: string) => void;
  onDone: (done: Done) => void;
}) {
  const { words, said, ready, names, selected, onType, onDone } = props;
  if (said.status === "unclear") {
    const lost = said.typing ? [] : said.unknown;
    const why = lost.length
      ? `Sorta doesn’t understand ${lost.map((word) => `**${plain(word)}**`).join(" or ")}.`
      : said.typing || !said.why
        ? "Keep typing. Say which files, and where they go."
        : plain(said.why[0].toUpperCase() + said.why.slice(1));
    const examples = EXAMPLES.map((example) => `- ${example}`).join("\n");
    return (
      <List.Item
        id="unclear"
        icon={said.typing ? Icon.Pencil : { source: Icon.ExclamationMark, tintColor: Color.Orange }}
        title={lost.length ? `“${lost[0]}” isn’t understood` : said.typing ? "Keep typing" : "Nothing moves"}
        detail={
          <Words markdown={`## Nothing moves\n\n${why}\n\nThis works:\n\n${examples}`}>
            {lost.length > 0 && (
              <List.Item.Detail.Metadata.TagList title="Not understood">
                {lost.map((word) => (
                  <List.Item.Detail.Metadata.TagList.Item key={word} text={word} color={Color.Red} />
                ))}
              </List.Item.Detail.Metadata.TagList>
            )}
            <Understood parts={said.parts} names={names} />
          </Words>
        }
      />
    );
  }
  const nothing = (
    <List.Item
      id="nothing"
      icon={Icon.MagnifyingGlass}
      title="No file fits"
      detail={
        <Words markdown={"## No file fits\n\nNothing moves. This is what Sorta looked for:"}>
          <Understood parts={said.parts} names={names} />
        </Words>
      }
    />
  );
  if (said.status === "found") {
    const files = said.folders.flatMap(({ root, files }) => files.map((file) => ({ ...file, root })));
    if (!files.length && !said.failed.length) {
      return nothing;
    }
    // They are already in this folder, so it is no choice.
    const places = names.folders.filter((folder) => said.folders.some(({ root }) => root !== folder));
    return (
      <>
        <List.Section title="Where should they go?">
          {[...places, undefined].map((path) => {
            const to = path ? name(path) : "Trash";
            return (
              <List.Item
                key={path ?? "trash"}
                icon={path ? { fileIcon: path } : Icon.Trash}
                title={to}
                detail={
                  <Words markdown={`## Found ${count(files.length)}\n\nSay where they go, such as “to ${plain(to)}”.`}>
                    <Understood parts={said.parts} names={names} />
                  </Words>
                }
                actions={
                  <ActionPanel>
                    <Action
                      title={`Add “to ${to}”`}
                      icon={Icon.ArrowRight}
                      onAction={() => onType(`${words} to ${path ? place(path, names.folders, names.home) : "Trash"}`)}
                    />
                  </ActionPanel>
                }
              />
            );
          })}
        </List.Section>
        <List.Section title={count(files.length)} subtitle={files.length > 100 ? "The first 100 shown" : undefined}>
          {files.slice(0, 100).map((file) => {
            const path = full(file.root, file.path);
            return (
              <List.Item
                key={path}
                id={path}
                icon={{ fileIcon: path }}
                title={name(file.path)}
                quickLook={{ path }}
                detail={
                  selected === path && <Found path={path} size={file.folder ? undefined : file.size} names={names} />
                }
                actions={
                  <ActionPanel>
                    <Action.ToggleQuickLook shortcut={Keyboard.Shortcut.Common.ToggleQuickLook} />
                    <Action.ShowInFinder path={path} />
                  </ActionPanel>
                }
              />
            );
          })}
          {said.failed.map(({ root, error }) => (
            <List.Item
              key={root}
              icon={Icon.ExclamationMark}
              title={name(root)}
              detail={<Words markdown={plain(error.message)} />}
            />
          ))}
        </List.Section>
      </>
    );
  }
  if (!said.folders.length && !said.failed.length) {
    return nothing;
  }
  return (
    <Files
      previews={said.folders}
      failed={said.failed}
      parts={said.parts}
      names={names}
      selected={selected}
      ready={ready}
      onDone={onDone}
    />
  );
}
