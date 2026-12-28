#!/usr/bin/env python3
"""Offline ONNX graph optimization for Conime build pipelines.

Optimizes an ONNX model with ONNX Runtime and writes an optimized model plus
a SHA256-based stamp file. The original model is never modified.

Targets:
  windows  -> ORT_ENABLE_ALL (graph optimizations + x86/NCHWc-friendly passes)
  android  -> ORT_ENABLE_EXTENDED (hardware-agnostic graph optimizations only)
"""

from __future__ import annotations

import argparse
import hashlib
import os
import sys
import tempfile
from pathlib import Path
from typing import Dict

try:
    import onnx  # type: ignore
    import onnxruntime as ort  # type: ignore
    _IMPORT_ERROR: ImportError | None = None
except ImportError as exc:  # pragma: no cover - handled after argparse
    onnx = None  # type: ignore
    ort = None  # type: ignore
    _IMPORT_ERROR = exc


def require_deps() -> None:
    if _IMPORT_ERROR is not None:
        print(f"[ERROR] Missing build dependency: {_IMPORT_ERROR}", file=sys.stderr)
        print(
            "[ERROR] Install dependencies with: python -m pip install -r scripts/requirements-build.txt",
            file=sys.stderr,
        )
        sys.exit(2)


def target_levels():
    return {
        "windows": ort.GraphOptimizationLevel.ORT_ENABLE_ALL,
        "android": ort.GraphOptimizationLevel.ORT_ENABLE_EXTENDED,
    }


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def build_stamp(input_path: Path, target: str) -> str:
    return f"sha256={sha256_file(input_path)}\ntarget={target}\nort={ort.__version__}\n"


def read_stamp(path: Path) -> str | None:
    try:
        return path.read_text(encoding="utf-8")
    except OSError:
        return None


def metadata_props(path: Path) -> Dict[str, str]:
    model = onnx.load(str(path), load_external_data=False)
    return {kv.key: kv.value for kv in model.metadata_props}


def opset_versions(path: Path) -> list[int]:
    model = onnx.load(str(path), load_external_data=False)
    return sorted({op.version for op in model.opset_import})


def verify_metadata(src: Path, dst: Path) -> None:
    src_meta = metadata_props(src)
    dst_meta = metadata_props(dst)
    missing = [k for k in src_meta if k not in dst_meta]
    if missing:
        raise RuntimeError(f"optimized model lost metadata keys: {missing}")
    changed = [
        k for k in src_meta if k in dst_meta and src_meta[k] != dst_meta[k]
    ]
    if changed:
        raise RuntimeError(f"optimized model changed metadata values: {changed}")


def verify_loadable(path: Path) -> None:
    opts = ort.SessionOptions()
    opts.graph_optimization_level = ort.GraphOptimizationLevel.ORT_DISABLE_ALL
    ort.InferenceSession(
        str(path), sess_options=opts, providers=["CPUExecutionProvider"]
    )


def optimize(input_path: Path, output_path: Path, target: str) -> None:
    opts = ort.SessionOptions()
    opts.graph_optimization_level = target_levels()[target]

    output_path.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = output_path.with_name(output_path.name + ".tmp.onnx")

    if tmp_path.exists():
        tmp_path.unlink()

    opts.optimized_model_filepath = str(tmp_path)
    try:
        # Build the session to trigger offline graph optimization + serialization.
        ort.InferenceSession(
            str(input_path), sess_options=opts, providers=["CPUExecutionProvider"]
        )
        if not tmp_path.exists():
            raise RuntimeError(f"ORT did not write optimized model to {tmp_path}")

        verify_metadata(input_path, tmp_path)
        verify_loadable(tmp_path)
        os.replace(tmp_path, output_path)
    except Exception:
        try:
            if tmp_path.exists():
                tmp_path.unlink()
        except OSError:
            pass
        raise


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Offline ONNX graph optimization for Conime (windows/android)."
    )
    parser.add_argument("--input", required=True, help="Source .onnx model path")
    parser.add_argument("--output", required=True, help="Optimized .onnx output path")
    parser.add_argument(
        "--target",
        required=True,
        choices=["windows", "android"],
        help="Optimization profile: windows (ORT_ENABLE_ALL) or android (ORT_ENABLE_EXTENDED)",
    )
    parser.add_argument(
        "--force",
        action="store_true",
        help="Ignore existing stamp/cache and re-optimize",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    require_deps()
    input_path = Path(args.input).resolve()
    output_path = Path(args.output).resolve()
    stamp_path = output_path.with_name(output_path.name + ".stamp")

    if not input_path.is_file():
        print(f"[ERROR] input model not found: {input_path}", file=sys.stderr)
        return 2

    print(f"[INFO] onnxruntime {ort.__version__} | target={args.target}")
    try:
        print(f"[INFO] opset_import={opset_versions(input_path)}")
    except Exception as exc:
        print(f"[ERROR] failed to read input ONNX model: {exc}", file=sys.stderr)
        return 2

    stamp = build_stamp(input_path, args.target)
    if (
        not args.force
        and output_path.is_file()
        and read_stamp(stamp_path) == stamp
    ):
        print(f"[SKIP] {output_path} is up to date")
        return 0

    try:
        optimize(input_path, output_path, args.target)
    except Exception as exc:
        print(f"[ERROR] optimization failed for {input_path}: {exc}", file=sys.stderr)
        return 1

    try:
        tmp_stamp = stamp_path.with_name(stamp_path.name + ".tmp")
        tmp_stamp.write_text(stamp, encoding="utf-8")
        os.replace(tmp_stamp, stamp_path)
    except OSError as exc:
        print(f"[ERROR] failed to write stamp: {exc}", file=sys.stderr)
        return 1

    print(f"[OK] {input_path} -> {output_path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

