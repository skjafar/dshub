#ifndef CNC_REGISTERS_H
#define CNC_REGISTERS_H
typedef struct PACKED { uint32_t R[15]; } ds_register_names_t;
#define DS_REGISTERS_READ_ONLY_COUNT 10
#endif
