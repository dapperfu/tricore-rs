# XCP server

`xcp.h`, `xcp_config.h`, `xcp_core.c` and `xcp_symbols.c` are unchanged copies from `examples/applications/Buttons_Pot_CAN_MPC5744P/xcp` of [DEVKIT-MPC5744P-Examples](https://github.com/dapperfu/DEVKIT-MPC5744P-Examples), commit 90f5d29. They come from the xcp-tooling project, `server/src`, commit 08c6502.

The rest belongs to this board:

| File | Content |
|---|---|
| `xcp_cfg.h` | configuration of the server for classic CAN |
| `KitXcp.h`, `KitXcp.c` | CAN, event and the memory that a master may access |
| `KitXcp.aml` | the part that the A2L files of all examples have in common |

An example that uses it has a header `XcpName.h` with `XCP_STATION_ID`, the name of its A2L file.
