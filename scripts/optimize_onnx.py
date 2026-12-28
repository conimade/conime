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


# Keep in sync with scripts/requirements-build.txt and with sherpa-onnx 2.0.4's
# bundled ONNX Runtime.
ONNX_MIN_VERSION = (1, 15, 0)
ONNX_MAX_VERSION = (1, 18, 0)  # exclusive
ORT_MIN_VERSION = (1, 17, 0)
ORT_MAX_VERSION = (1, 20, 0)  # exclusive
MAX_SUPPORTED_OPSET = 21
MAX_CONTRIB_OPSET_VERSION = 1
CONTRIB_DOMAIN = "com.microsoft"


def require_deps() -> None:
    if _IMPORT_ERROR is not None:
        print(f"[ERROR] Missing build dependency: {_IMPORT_ERROR}", file=sys.stderr)
        print(
            "[ERROR] Install dependencies with: python -m pip install -r scripts/requirements-build.txt",
            file=sys.stderr,
        )
        sys.exit(2)


def _parse_version(version: str) -> tuple[int, int, int]:
    parts: list[int] = []
    for piece in str(version).split("."):
        digits = ""
        for ch in piece:
            if not ch.isdigit():
                break
            digits += ch
        if not digits:
            break
        parts.append(int(digits))
    while len(parts) < 3:
        parts.append(0)
    return parts[0], parts[1], parts[2]


def version_in_range(
    version: str, minimum: tuple[int, int, int], maximum: tuple[int, int, int]
) -> bool:
    parsed = _parse_version(version)
    return minimum <= parsed < maximum


def format_version_range(
    minimum: tuple[int, int, int], maximum: tuple[int, int, int]
) -> str:
    return f">={'.'.join(map(str, minimum))},<{'.'.join(map(str, maximum))}"


def warn_dependency_versions() -> None:
    onnx_version = getattr(onnx, "__version__", "unknown")
    ort_version = getattr(ort, "__version__", "unknown")
    if not version_in_range(onnx_version, ONNX_MIN_VERSION, ONNX_MAX_VERSION):
        print(
            f"[WARN] onnx {onnx_version} is outside the locked build range "
            f"{format_version_range(ONNX_MIN_VERSION, ONNX_MAX_VERSION)} "
            "(scripts/requirements-build.txt); exported graphs may not match "
            "sherpa-onnx 2.0.4's bundled ONNX Runtime."
        )
    if not version_in_range(ort_version, ORT_MIN_VERSION, ORT_MAX_VERSION):
        print(
            f"[WARN] onnxruntime {ort_version} is outside the locked build range "
            f"{format_version_range(ORT_MIN_VERSION, ORT_MAX_VERSION)} "
            "(scripts/requirements-build.txt); optimized graphs may contain ops "
            "unsupported by sherpa-onnx 2.0.4's bundled ONNX Runtime."
        )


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


def inspect_model(path: Path) -> tuple[list[tuple[str, int]], list[str]]:
    model = onnx.load(str(path), load_external_data=False)
    opsets = sorted(
        (op.domain or "ai.onnx", int(op.version)) for op in model.opset_import
    )
    contrib_ops = sorted(
        {node.op_type for node in model.graph.node if node.domain == CONTRIB_DOMAIN}
    )
    return opsets, contrib_ops


def format_opset_imports(opsets: list[tuple[str, int]]) -> str:
    return ", ".join(f"{domain}={version}" for domain, version in opsets)


def warn_model_compatibility(
    path: Path,
    opsets: list[tuple[str, int]],
    contrib_ops: list[str],
    role: str,
) -> None:
    default_opset = max(
        (version for domain, version in opsets if domain == "ai.onnx"), default=0
    )
    if default_opset > MAX_SUPPORTED_OPSET:
        print(
            f"[WARN] {role} {path}: ai.onnx opset {default_opset} is newer than "
            f"the conservative safe opset {MAX_SUPPORTED_OPSET}; "
            "sherpa-onnx 2.0.4's bundled ONNX Runtime may reject this model."
        )

    contrib_versions = sorted(
        {version for domain, version in opsets if domain == CONTRIB_DOMAIN}
    )
    # ORT may serialize extra domain opset imports even when no contrib ops are
    # used, so only warn on an actual contrib node or an unsupported contrib opset.
    if not contrib_ops and not any(v > MAX_CONTRIB_OPSET_VERSION for v in contrib_versions):
        return

    contrib_opset = (
        ",".join(str(v) for v in contrib_versions)
        if contrib_versions
        else "unspecified"
    )
    risk = ""
    if any(v > MAX_CONTRIB_OPSET_VERSION for v in contrib_versions):
        risk = f" (contrib opset > {MAX_CONTRIB_OPSET_VERSION})"
    ops_text = ", ".join(contrib_ops) if contrib_ops else "none"
    print(
        f"[WARN] {role} {path}: {CONTRIB_DOMAIN} opset={contrib_opset}, "
        f"ops=[{ops_text}]{risk}; verify these ops are supported by "
        "sherpa-onnx 2.0.4's bundled ONNX Runtime, otherwise fall back to the raw model."
    )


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

    print(
        f"[INFO] onnx {onnx.__version__} | onnxruntime {ort.__version__} | "
        f"target={args.target}"
    )
    warn_dependency_versions()

    if not input_path.is_file():
        print(f"[ERROR] input model not found: {input_path}", file=sys.stderr)
        return 2

    try:
        opsets, contrib_ops = inspect_model(input_path)
    except Exception as exc:
        print(f"[ERROR] failed to read input ONNX model: {exc}", file=sys.stderr)
        return 2
    print(f"[INFO] input opset_import={format_opset_imports(opsets)}")
    warn_model_compatibility(input_path, opsets, contrib_ops, "input model")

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
        out_opsets, out_contrib_ops = inspect_model(output_path)
        print(f"[INFO] optimized opset_import={format_opset_imports(out_opsets)}")
        warn_model_compatibility(
            output_path, out_opsets, out_contrib_ops, "optimized model"
        )
    except Exception as exc:
        print(f"[WARN] failed to inspect optimized model {output_path}: {exc}")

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

