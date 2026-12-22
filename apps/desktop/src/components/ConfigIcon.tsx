import { Flask, Gradle, type Icon, Leaf, Maven, Remote, Tomcat as TomcatIcon, Window } from "../icons";
import type { RunKind } from "../bindings/RunKind";
import type { Key } from "../i18n";

export const kinds: Record<RunKind, { icon: Icon; tone: string; title: Key }> = {
  application: { icon: Window, tone: "blue", title: "configs.application" },
  springBoot: { icon: Leaf, tone: "green", title: "configs.springBoot" },
  tomcat: { icon: TomcatIcon, tone: "orange", title: "configs.tomcat" },
  junit: { icon: Flask, tone: "green", title: "configs.junit" },
  maven: { icon: Maven, tone: "orange", title: "configs.maven" },
  gradle: { icon: Gradle, tone: "blue", title: "configs.gradle" },
  remote: { icon: Remote, tone: "purple", title: "configs.remote" },
};

export function ConfigIcon({ kind, size = 14 }: { kind: RunKind; size?: number }) {
  const { icon: Icon, tone } = kinds[kind];
  return <Icon className={`icon tone-${tone}`} size={size} />;
}
