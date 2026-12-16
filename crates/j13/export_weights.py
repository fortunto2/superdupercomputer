"""Export a plain state_dict to a versioned JSON manifest and little-endian f32 blob."""
import argparse
import json
from pathlib import Path

import torch


def export(state, path):
    names = set(state)
    if names == {"W"} and tuple(state["W"].shape) == (1024,):
        kind = "cram"
    elif "core.out.weight" in names:
        kind = "pair"
    elif "inp.weight" in names and state["inp.weight"].shape[1] == 10 and "gw" not in names:
        kind = "eq"
    else:
        raise ValueError("Expected EqNet, PairNet or CRAM state_dict")
    path = Path(path).with_suffix(".json")
    blob = path.with_suffix(".bin")
    header = {"version": 1, "kind": kind, "blob": blob.name, "tensors": {}}
    with blob.open("wb") as out:
        for name, tensor in sorted(state.items()):
            raw = tensor.detach().cpu().float().contiguous().numpy().astype("<f4", copy=False)
            header["tensors"][name] = {"shape": list(raw.shape), "offset": out.tell()}
            out.write(raw.tobytes())
    path.write_text(json.dumps(header, indent=2) + "\n")
    return path


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkpoint", type=Path)
    parser.add_argument("output", type=Path, help="output basename or .json path")
    args = parser.parse_args()
    checkpoint = torch.load(args.checkpoint, map_location="cpu", weights_only=True)
    print(export(checkpoint.get("state_dict", checkpoint), args.output))
