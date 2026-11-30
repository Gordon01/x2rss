{ pkgs, ... }:
{
  perSystem =
    { pkgs, ... }:
    {
      packages.qwen35-4b-gguf = pkgs.fetchurl {
        name = "Qwen3.5-4B-Q4_K_M.gguf";
        url = "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/e87f176479d0855a907a41277aca2f8ee7a09523/Qwen3.5-4B-Q4_K_M.gguf";
        sha256 = "190ixxlzpl8012kkhfb02f9nzns9c0a22n25c8z4csszzy37kzh0";
      };
    };
}
