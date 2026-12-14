import React from "react";
import { Composition } from "remotion";
import { SCENES } from "./scenes";
import { Scene } from "./Scene";

export const RemotionRoot: React.FC = () => (
  <>
    {Object.entries(SCENES).map(([id, s]) => (
      <Composition
        key={id}
        id={id}
        component={Scene}
        durationInFrames={Math.round(s.duration * s.fps)}
        fps={s.fps}
        width={s.width}
        height={s.height}
        defaultProps={{ sceneId: id }}
      />
    ))}
  </>
);
