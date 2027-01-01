/** ブラウザだけで動く Web 版か (`npm run build:web`)。デスクトップ版のビルドではいつも false */
export const WEB = import.meta.env.MODE === "web";
