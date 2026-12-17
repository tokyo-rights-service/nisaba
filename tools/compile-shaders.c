// WSL build helper. Use the host's Windows D3D compiler with the entry points
// and shader profiles from gpui_renderer_d3d11 0.3.0's build script.
#define COBJMACROS
#include <d3dcompiler.h>
#include <stdio.h>

static int compile(const wchar_t *source, const char *entry, const char *profile,
                   const wchar_t *output) {
    ID3DBlob *code = NULL, *messages = NULL;
    HRESULT result = D3DCompileFromFile(source, NULL, NULL, entry, profile,
                                         D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &code, &messages);
    if (messages) {
        fwrite(ID3D10Blob_GetBufferPointer(messages), 1, ID3D10Blob_GetBufferSize(messages), stderr);
        ID3D10Blob_Release(messages);
    }
    if (SUCCEEDED(result)) {
        result = D3DWriteBlobToFile(code, output, TRUE);
        ID3D10Blob_Release(code);
    }
    if (FAILED(result)) {
        fprintf(stderr, "%s: HRESULT 0x%08lx\n", entry, (unsigned long)result);
        return 1;
    }
    return 0;
}

int wmain(int argc, wchar_t **argv) {
    if (argc != 3 || !SetCurrentDirectoryW(argv[2])) {
        fprintf(stderr, "Expected an absolute shader path and an output directory\n");
        return 1;
    }
#define PAIR(name) \
    if (compile(argv[1], #name "_vertex", "vs_4_1", #name L"_vs.cso") || \
        compile(argv[1], #name "_fragment", "ps_4_1", #name L"_ps.cso")) return 1
    PAIR(quad);
    PAIR(opaque_quad);
    PAIR(shadow);
    PAIR(path_tile);
    PAIR(underline);
    PAIR(monochrome_sprite);
    PAIR(subpixel_sprite);
    PAIR(polychrome_sprite);
    return 0;
}
