/**
 * MIT License
 *
 * Copyright (c) 2026 wangneal
 *
 * Permission is hereby granted, free of charge, to any person obtaining a copy
 * of this software and associated documentation files (the "Software"), to deal
 * in the Software without restriction, including without limitation the rights
 * to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
 * copies of the Software, and to permit persons to whom the Software is
 * furnished to do so, subject to the following conditions:
 *
 * The above copyright notice and this permission notice shall be included in all
 * copies or substantial portions of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
 * IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
 * FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
 * AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
 * LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
 * OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
 * SOFTWARE.
 */

import { useState, useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { Box, Typography, IconButton } from "@mui/material";
import { platform } from "@tauri-apps/plugin-os";
import { useSnackbar } from "../contexts/SnackbarContext";
import ClearIcon from "@mui/icons-material/Clear";

function KeyCap({ label }: { label: string }) {
  return (
    <Box
      component="kbd"
      sx={{
        display: "inline-flex",
        alignItems: "center",
        px: 0.75,
        py: 0.2,
        borderRadius: 0.75,
        border: 1,
        borderColor: "divider",
        bgcolor: "rgba(201, 169, 110, 0.08)",
        color: "text.primary",
        fontFamily: "ui-monospace, SFMono-Regular, Menlo, Consolas, monospace",
        fontSize: "0.75rem",
        lineHeight: 1.4,
        userSelect: "none",
      }}
    >
      {label}
    </Box>
  );
}

function ComboKeys({ combo }: { combo: string }) {
  const parts = combo.split("+");
  return (
    <Box sx={{ width: "100%", display: "flex", alignItems: "center", gap: 0.5 }}>
      {parts.map((key, index) => (
        <Box key={index} sx={{ display: "flex", alignItems: "center", gap: 0.5 }}>
          <KeyCap label={key} />
          {index < parts.length - 1 && (
            <Typography sx={{ fontSize: "0.875rem", color: "text.secondary" }}>+</Typography>
          )}
        </Box>
      ))}
    </Box>
  );
}

interface ShortcutFieldProps {
  value: string;
  onChange: (shortcut: string) => void;
  disable?: boolean;
  minWidth?: string;
}

export default function ShortcutField({ value, onChange, disable = false, minWidth = "10rem" }: ShortcutFieldProps) {
  const { t } = useTranslation();
  const [isRecording, setIsRecording] = useState(false);
  const [currentCombo, setCurrentCombo] = useState("");
  const [isHovered, setIsHovered] = useState(false);
  const { notify } = useSnackbar();
  const inputRef = useRef<HTMLDivElement>(null);
  const osRef = useRef<string>("");

  useEffect(() => {
    osRef.current = platform();
  }, []);

  const collectModifierKeys = (event: React.KeyboardEvent<HTMLDivElement>): string[] | null => {
    const keys: string[] = [];
    if (event.ctrlKey) keys.push("Ctrl");
    if (event.shiftKey) keys.push("Shift");
    if (event.altKey) keys.push("Alt");

    if (event.metaKey) {
      switch (osRef.current) {
        case "windows":
          notify("不支持使用 Win 键作为快捷键", "warning");
          return null;
        case "macos":
          keys.push("Command");
          break;
        case "linux":
          notify("不支持使用 Meta 键作为快捷键", "warning");
          return null;
      }
    }
    return keys;
  };

  const handleShortcutKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (!isRecording) return;

    event.preventDefault();
    event.stopPropagation();

    const keys = collectModifierKeys(event);
    if (!keys) return;

    const isModifierKey = ["Control", "Shift", "Alt", "Meta"].includes(event.key);

    if (!isModifierKey) {
      let mainKey = event.key;

      if (event.code.startsWith("Digit")) {
        mainKey = event.code.replace("Digit", "");
      } else if (event.code.startsWith("Key")) {
        mainKey = event.code.replace("Key", "");
      } else if (event.code.startsWith("Arrow")) {
        mainKey = event.code;
      } else if (event.code === "Minus") {
        mainKey = "-";
      } else if (event.code === "Equal") {
        mainKey = "=";
      } else if (event.code === "Backquote") {
        mainKey = "`";
      } else if (event.code === "BracketLeft") {
        mainKey = "[";
      } else if (event.code === "BracketRight") {
        mainKey = "]";
      } else if (event.code === "Backslash") {
        mainKey = "\\";
      } else if (event.code === "Semicolon") {
        mainKey = ";";
      } else if (event.code === "Quote") {
        mainKey = "'";
      } else if (event.code === "Comma") {
        mainKey = ",";
      } else if (event.code === "Period") {
        mainKey = ".";
      } else if (event.code === "Slash") {
        mainKey = "/";
      } else if (event.code === "Space") {
        mainKey = "Space";
      } else {
        mainKey = event.key.length === 1 ? event.key.toUpperCase() : event.key;
      }
      keys.push(mainKey);
    }

    const combo = keys.join("+");
    setCurrentCombo(combo);

    if (!isModifierKey) {
      onChange(combo);
      setIsRecording(false);
      setCurrentCombo("");
    }
  };

  const handleShortcutKeyUp = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (!isRecording) return;

    event.preventDefault();
    event.stopPropagation();

    const keys = collectModifierKeys(event);
    if (!keys) return;
    setCurrentCombo(keys.join("+"));
  };

  const handleStartRecording = () => {
    if (disable) return;
    setIsRecording(true);
    setCurrentCombo("");
  };

  useEffect(() => {
    if (isRecording && inputRef.current) {
      inputRef.current.focus();
    }
  }, [isRecording]);

  const handleCancelRecording = () => {
    if (currentCombo) {
      const modifierKeys = ["Ctrl", "Shift", "Alt", "Meta"];
      const keys = currentCombo.split("+");
      if (keys.some(key => !modifierKeys.includes(key))) {
        onChange(currentCombo);
      }
    }

    setIsRecording(false);
    setCurrentCombo("");
  };

  const handleClear = (event: React.MouseEvent) => {
    event.stopPropagation();
    onChange("");
  };

  return (
    <Box
      sx={{
        display: "flex",
        alignItems: "center",
        gap: 2,
        border: 1,
        borderColor: "divider",
        borderRadius: 1,
        padding: "0.5rem 0.75rem",
        minWidth,
        backgroundColor: disable ? "action.disabledBackground" : isRecording ? "action.selected" : "background.paper",
        cursor: disable ? "not-allowed" : "pointer",
        opacity: disable ? 0.7 : 1,
      }}
      onClick={handleStartRecording}
      onMouseEnter={() => setIsHovered(true)}
      onMouseLeave={() => setIsHovered(false)}
    >
      {isRecording ? (
        <Box
          ref={inputRef}
          sx={{ width: "100%", display: "flex", alignItems: "center", outline: "none" }}
          onKeyDown={handleShortcutKeyDown}
          onKeyUp={handleShortcutKeyUp}
          onBlur={handleCancelRecording}
          tabIndex={0}
        >
          {currentCombo ? <ComboKeys combo={currentCombo} /> : <KeyCap label={t("shortcut.press")} />}
        </Box>
      ) : value ? (
        <ComboKeys combo={value} />
      ) : (
        <Box sx={{ width: "100%", display: "flex", alignItems: "center" }}>
          <KeyCap label={t("shortcut.notSet")} />
        </Box>
      )}
      {!isRecording && value && isHovered && (
        <IconButton
          size="small"
          onClick={handleClear}
          sx={{
            display: disable ? "none" : "flex",
            padding: "0.25rem",
            "&:hover": {
              backgroundColor: "action.hover",
            },
          }}
        >
          <ClearIcon sx={{ fontSize: "1rem", color: "text.secondary" }} />
        </IconButton>
      )}
    </Box>
  );
}
