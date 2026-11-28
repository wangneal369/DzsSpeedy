import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import zhCN from "./locales/zh-CN.json";
import zhTW from "./locales/zh-TW.json";
import jaJP from "./locales/ja-JP.json";
import koKR from "./locales/ko-KR.json";
import deDE from "./locales/de-DE.json";
import frFR from "./locales/fr-FR.json";
import enUS from "./locales/en-US.json";
import { loadSettings } from "./store/settings";

i18n.use(initReactI18next).init({
  resources: {
    "zh-CN": { translation: zhCN },
    "zh-TW": { translation: zhTW },
    "ja-JP": { translation: jaJP },
    "ko-KR": { translation: koKR },
    "de-DE": { translation: deDE },
    "fr-FR": { translation: frFR },
    "en-US": { translation: enUS },
  },
  lng: "zh-CN",
  fallbackLng: "zh-CN",
  interpolation: { escapeValue: false },
});

document.documentElement.lang = i18n.language;
i18n.on("languageChanged", lng => {
  document.documentElement.lang = lng;
});

// Sync language from persisted settings on startup
loadSettings()
  .then(saved => {
    if (saved.language && saved.language !== i18n.language) {
      i18n.changeLanguage(saved.language);
    }
  })
  .catch(() => {});

export default i18n;
