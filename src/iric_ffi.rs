//! `iriclib.dll` および `hdf5.dll` を実行時に動的ロードして呼び出す FFI モジュール。

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_uint, c_void};
use std::path::Path;
use std::ptr;

use anyhow::{anyhow, Context, Result};
use libloading::Library;

/// 読み込み専用オープンモード
pub const IRIC_MODE_READ: c_int = 0;
/// 新規作成オープンモード
pub const IRIC_MODE_WRITE: c_int = 1;
/// 更新オープンモード
pub const IRIC_MODE_MODIFY: c_int = 2;

/// DLL 検索パスに指定ディレクトリ群を先頭追加する。
pub fn prepend_dll_dirs_to_path(dll_dirs: &[&Path]) {
    let current = std::env::var_os("PATH").unwrap_or_default();
    let mut paths: Vec<std::path::PathBuf> = std::env::split_paths(&current).collect();
    // 逆順に先頭へ挿入して dll_dirs の優先順を維持する
    for dir in dll_dirs.iter().rev() {
        let dir_buf = dir.to_path_buf();
        if !paths.contains(&dir_buf) {
            paths.insert(0, dir_buf);
        }
    }
    if let Ok(joined) = std::env::join_paths(paths) {
        std::env::set_var("PATH", joined);
    }
}

/// エラーコードを検査して 0 以外ならエラーに変換する。
fn check_ier(func: &str, ier: c_int) -> Result<()> {
    if ier == 0 {
        Ok(())
    } else {
        Err(anyhow!("{func} がエラーコード {ier} で失敗しました"))
    }
}

/// 文字列を CString に変換する。
fn to_cstr(s: &str) -> Result<CString> {
    CString::new(s).with_context(|| format!("NUL 文字を含む文字列は指定できません: {s}"))
}

/// `iriclib.dll` のラッパー。必要な関数を安全に呼び出す。
pub struct IricLib {
    lib: Library,
}

impl IricLib {
    /// 指定された DLL パスと依存 DLL ディレクトリから `iriclib.dll` を読み込む。
    pub fn load(iriclib_dll: &Path, dll_dirs: &[&Path]) -> Result<Self> {
        prepend_dll_dirs_to_path(dll_dirs);
        // SAFETY: iriclib.dll は標準 C ABI 関数のみをエクスポートしており、
        // ロード前に依存 DLL の配置ディレクトリを PATH に追加している。
        let lib = unsafe { Library::new(iriclib_dll) }
            .with_context(|| format!("iriclib.dll のロードに失敗しました: {}", iriclib_dll.display()))?;
        Ok(Self { lib })
    }

    /// CGNS ファイルを開き、RAII ハンドルを返す。
    pub fn open<'a>(&'a self, path: &Path, mode: c_int) -> Result<IricFile<'a>> {
        type FnOpen = unsafe extern "C" fn(*const c_char, c_int, *mut c_int) -> c_int;
        let path_str = path.to_string_lossy();
        let c_path = to_cstr(&path_str)?;
        let mut fid: c_int = 0;

        unsafe {
            let func: libloading::Symbol<FnOpen> = self.lib.get(b"cg_iRIC_Open\0")?;
            let ier = func(c_path.as_ptr(), mode, &mut fid);
            check_ier("cg_iRIC_Open", ier)?;
        }
        Ok(IricFile { lib: self, fid })
    }

    fn close_fid(&self, fid: c_int) -> Result<()> {
        type FnClose = unsafe extern "C" fn(c_int) -> c_int;
        unsafe {
            let func: libloading::Symbol<FnClose> = self.lib.get(b"cg_iRIC_Close\0")?;
            let ier = func(fid);
            check_ier("cg_iRIC_Close", ier)
        }
    }
}

/// 開いた CGNS ファイルの RAII ハンドル。Drop 時に自動でクローズする。
pub struct IricFile<'a> {
    lib: &'a IricLib,
    fid: c_int,
}

impl<'a> IricFile<'a> {
    /// 明示的にファイルを閉じる（Drop 前のエラー検知用）。
    pub fn close(mut self) -> Result<()> {
        let fid = self.fid;
        self.fid = 0;
        if fid != 0 {
            self.lib.close_fid(fid)?;
        }
        Ok(())
    }

    pub fn read_integer(&self, name: &str) -> Result<i32> {
        type Fn = unsafe extern "C" fn(c_int, *const c_char, *mut c_int) -> c_int;
        let c_name = to_cstr(name)?;
        let mut val: c_int = 0;
        unsafe {
            let func: libloading::Symbol<Fn> = self.lib.lib.get(b"cg_iRIC_Read_Integer\0")?;
            check_ier("cg_iRIC_Read_Integer", func(self.fid, c_name.as_ptr(), &mut val))?;
        }
        Ok(val)
    }

    pub fn read_real(&self, name: &str) -> Result<f64> {
        type Fn = unsafe extern "C" fn(c_int, *const c_char, *mut f64) -> c_int;
        let c_name = to_cstr(name)?;
        let mut val: f64 = 0.0;
        unsafe {
            let func: libloading::Symbol<Fn> = self.lib.lib.get(b"cg_iRIC_Read_Real\0")?;
            check_ier("cg_iRIC_Read_Real", func(self.fid, c_name.as_ptr(), &mut val))?;
        }
        Ok(val)
    }

    pub fn read_string(&self, name: &str) -> Result<String> {
        type FnLen = unsafe extern "C" fn(c_int, *const c_char, *mut c_int) -> c_int;
        type FnRead = unsafe extern "C" fn(c_int, *const c_char, *mut c_char) -> c_int;
        let c_name = to_cstr(name)?;
        let mut len: c_int = 0;
        unsafe {
            let f_len: libloading::Symbol<FnLen> = self.lib.lib.get(b"cg_iRIC_Read_StringLen\0")?;
            check_ier("cg_iRIC_Read_StringLen", f_len(self.fid, c_name.as_ptr(), &mut len))?;
            let mut buf = vec![0u8; (len.max(0) as usize) + 1];
            let f_read: libloading::Symbol<FnRead> = self.lib.lib.get(b"cg_iRIC_Read_String\0")?;
            check_ier(
                "cg_iRIC_Read_String",
                f_read(self.fid, c_name.as_ptr(), buf.as_mut_ptr() as *mut c_char),
            )?;
            let cstr = CStr::from_ptr(buf.as_ptr() as *const c_char);
            Ok(cstr.to_string_lossy().into_owned())
        }
    }

    pub fn write_integer(&self, name: &str, value: i32) -> Result<()> {
        type Fn = unsafe extern "C" fn(c_int, *const c_char, c_int) -> c_int;
        let c_name = to_cstr(name)?;
        unsafe {
            let func: libloading::Symbol<Fn> = self.lib.lib.get(b"cg_iRIC_Write_Integer\0")?;
            check_ier("cg_iRIC_Write_Integer", func(self.fid, c_name.as_ptr(), value))
        }
    }

    pub fn write_real(&self, name: &str, value: f64) -> Result<()> {
        type Fn = unsafe extern "C" fn(c_int, *const c_char, f64) -> c_int;
        let c_name = to_cstr(name)?;
        unsafe {
            let func: libloading::Symbol<Fn> = self.lib.lib.get(b"cg_iRIC_Write_Real\0")?;
            check_ier("cg_iRIC_Write_Real", func(self.fid, c_name.as_ptr(), value))
        }
    }

    pub fn write_string(&self, name: &str, value: &str) -> Result<()> {
        type Fn = unsafe extern "C" fn(c_int, *const c_char, *const c_char) -> c_int;
        let c_name = to_cstr(name)?;
        let c_val = to_cstr(value)?;
        unsafe {
            let func: libloading::Symbol<Fn> = self.lib.lib.get(b"cg_iRIC_Write_String\0")?;
            check_ier(
                "cg_iRIC_Write_String",
                func(self.fid, c_name.as_ptr(), c_val.as_ptr()),
            )
        }
    }

    pub fn read_functional_size(&self, name: &str) -> Result<usize> {
        type Fn = unsafe extern "C" fn(c_int, *const c_char, *mut c_int) -> c_int;
        let c_name = to_cstr(name)?;
        let mut size: c_int = 0;
        unsafe {
            let func: libloading::Symbol<Fn> = self.lib.lib.get(b"cg_iRIC_Read_FunctionalSize\0")?;
            check_ier(
                "cg_iRIC_Read_FunctionalSize",
                func(self.fid, c_name.as_ptr(), &mut size),
            )?;
        }
        Ok(size.max(0) as usize)
    }

    pub fn read_functional_with_name(&self, name: &str, param_name: &str) -> Result<Vec<f64>> {
        type Fn = unsafe extern "C" fn(c_int, *const c_char, *const c_char, *mut f64) -> c_int;
        let size = self.read_functional_size(name)?;
        let mut buf = vec![0.0f64; size];
        if size == 0 {
            return Ok(buf);
        }
        let c_name = to_cstr(name)?;
        let c_param = to_cstr(param_name)?;
        unsafe {
            let func: libloading::Symbol<Fn> =
                self.lib.lib.get(b"cg_iRIC_Read_FunctionalWithName\0")?;
            check_ier(
                "cg_iRIC_Read_FunctionalWithName",
                func(self.fid, c_name.as_ptr(), c_param.as_ptr(), buf.as_mut_ptr()),
            )?;
        }
        Ok(buf)
    }

    pub fn write_functional(&self, name: &str, x: &[f64], y: &[f64]) -> Result<()> {
        type Fn = unsafe extern "C" fn(c_int, *const c_char, c_int, *mut f64, *mut f64) -> c_int;
        if x.len() != y.len() {
            return Err(anyhow!("Functional 配列の長さが一致しません"));
        }
        let c_name = to_cstr(name)?;
        let mut x_buf = x.to_vec();
        let mut y_buf = y.to_vec();
        unsafe {
            let func: libloading::Symbol<Fn> = self.lib.lib.get(b"cg_iRIC_Write_Functional\0")?;
            check_ier(
                "cg_iRIC_Write_Functional",
                func(
                    self.fid,
                    c_name.as_ptr(),
                    x_buf.len() as c_int,
                    x_buf.as_mut_ptr(),
                    y_buf.as_mut_ptr(),
                ),
            )
        }
    }

    pub fn write_functional_with_name(
        &self,
        name: &str,
        param_name: &str,
        values: &[f64],
    ) -> Result<()> {
        type Fn =
            unsafe extern "C" fn(c_int, *const c_char, *const c_char, c_int, *mut f64) -> c_int;
        let c_name = to_cstr(name)?;
        let c_param = to_cstr(param_name)?;
        let mut buf = values.to_vec();
        unsafe {
            let func: libloading::Symbol<Fn> =
                self.lib.lib.get(b"cg_iRIC_Write_FunctionalWithName\0")?;
            check_ier(
                "cg_iRIC_Write_FunctionalWithName",
                func(
                    self.fid,
                    c_name.as_ptr(),
                    c_param.as_ptr(),
                    buf.len() as c_int,
                    buf.as_mut_ptr(),
                ),
            )
        }
    }

    pub fn read_grid2d_str_size(&self) -> Result<(i32, i32)> {
        type Fn = unsafe extern "C" fn(c_int, *mut c_int, *mut c_int) -> c_int;
        let (mut isize, mut jsize) = (0, 0);
        unsafe {
            let func: libloading::Symbol<Fn> =
                self.lib.lib.get(b"cg_iRIC_Read_Grid2d_Str_Size\0")?;
            check_ier(
                "cg_iRIC_Read_Grid2d_Str_Size",
                func(self.fid, &mut isize, &mut jsize),
            )?;
        }
        Ok((isize, jsize))
    }

    pub fn read_grid_node_count(&self) -> Result<i32> {
        type Fn = unsafe extern "C" fn(c_int, *mut c_int) -> c_int;
        let mut count = 0;
        unsafe {
            let func: libloading::Symbol<Fn> =
                self.lib.lib.get(b"cg_iRIC_Read_Grid_NodeCount\0")?;
            check_ier("cg_iRIC_Read_Grid_NodeCount", func(self.fid, &mut count))?;
        }
        Ok(count)
    }

    pub fn read_grid_cell_count(&self) -> Result<i32> {
        type Fn = unsafe extern "C" fn(c_int, *mut c_int) -> c_int;
        let mut count = 0;
        unsafe {
            let func: libloading::Symbol<Fn> =
                self.lib.lib.get(b"cg_iRIC_Read_Grid_CellCount\0")?;
            check_ier("cg_iRIC_Read_Grid_CellCount", func(self.fid, &mut count))?;
        }
        Ok(count)
    }

    pub fn write_grid2d_coords(&self, isize: i32, jsize: i32, x: &[f64], y: &[f64]) -> Result<()> {
        type Fn = unsafe extern "C" fn(c_int, c_int, c_int, *mut f64, *mut f64) -> c_int;
        let mut x_buf = x.to_vec();
        let mut y_buf = y.to_vec();
        unsafe {
            let func: libloading::Symbol<Fn> =
                self.lib.lib.get(b"cg_iRIC_Write_Grid2d_Coords\0")?;
            check_ier(
                "cg_iRIC_Write_Grid2d_Coords",
                func(
                    self.fid,
                    isize,
                    jsize,
                    x_buf.as_mut_ptr(),
                    y_buf.as_mut_ptr(),
                ),
            )
        }
    }

    /// 格子属性（実数配列）を指定 C シンボルで書き込む。
    pub fn write_grid_real_array(&self, symbol: &[u8], name: &str, values: &[f64]) -> Result<()> {
        type Fn = unsafe extern "C" fn(c_int, *const c_char, *mut f64) -> c_int;
        let c_name = to_cstr(name)?;
        let mut buf = values.to_vec();
        unsafe {
            let func: libloading::Symbol<Fn> = self.lib.lib.get(symbol)?;
            check_ier(
                &String::from_utf8_lossy(symbol),
                func(self.fid, c_name.as_ptr(), buf.as_mut_ptr()),
            )
        }
    }

    /// 格子属性（整数配列）を指定 C シンボルで書き込む。
    pub fn write_grid_int_array(&self, symbol: &[u8], name: &str, values: &[i32]) -> Result<()> {
        type Fn = unsafe extern "C" fn(c_int, *const c_char, *mut c_int) -> c_int;
        let c_name = to_cstr(name)?;
        let mut buf = values.to_vec();
        unsafe {
            let func: libloading::Symbol<Fn> = self.lib.lib.get(symbol)?;
            check_ier(
                &String::from_utf8_lossy(symbol),
                func(self.fid, c_name.as_ptr(), buf.as_mut_ptr()),
            )
        }
    }

    pub fn read_sol_count(&self) -> Result<i32> {
        type Fn = unsafe extern "C" fn(c_int, *mut c_int) -> c_int;
        let mut count = 0;
        unsafe {
            let func: libloading::Symbol<Fn> = self.lib.lib.get(b"cg_iRIC_Read_Sol_Count\0")?;
            check_ier("cg_iRIC_Read_Sol_Count", func(self.fid, &mut count))?;
        }
        Ok(count)
    }

    pub fn read_sol_time(&self, step: i32) -> Result<f64> {
        type Fn = unsafe extern "C" fn(c_int, c_int, *mut f64) -> c_int;
        let mut t = 0.0;
        unsafe {
            let func: libloading::Symbol<Fn> = self.lib.lib.get(b"cg_iRIC_Read_Sol_Time\0")?;
            check_ier("cg_iRIC_Read_Sol_Time", func(self.fid, step, &mut t))?;
        }
        Ok(t)
    }

    pub fn read_sol_node_real(&self, step: i32, name: &str, node_count: usize) -> Result<Vec<f64>> {
        type Fn = unsafe extern "C" fn(c_int, c_int, *const c_char, *mut f64) -> c_int;
        let c_name = to_cstr(name)?;
        let mut buf = vec![0.0f64; node_count];
        unsafe {
            let func: libloading::Symbol<Fn> =
                self.lib.lib.get(b"cg_iRIC_Read_Sol_Node_Real\0")?;
            check_ier(
                "cg_iRIC_Read_Sol_Node_Real",
                func(self.fid, step, c_name.as_ptr(), buf.as_mut_ptr()),
            )?;
        }
        Ok(buf)
    }
}

impl<'a> Drop for IricFile<'a> {
    fn drop(&mut self) {
        if self.fid != 0 {
            let _ = self.lib.close_fid(self.fid);
            self.fid = 0;
        }
    }
}

/// CGNS ファイル内に `BaseIterativeData` グループが存在するか `hdf5.dll` 経由で事前確認する。
///
/// `iriclib_v4` では `IRIC_MODE_READ` で解が無いファイルに `cg_iRIC_Read_Sol_Count` を呼ぶと
/// `biterData()` が `nullptr` を返してアクセス違反になるため、安全のために事前判定する。
pub fn has_base_iterative_data(hdf5_dll: &Path, cgns_path: &Path) -> bool {
    type Hid = i64;
    type Herr = c_int;
    type FnEget = unsafe extern "C" fn(Hid, *mut *mut c_void, *mut *mut c_void) -> Herr;
    type FnEset = unsafe extern "C" fn(Hid, *mut c_void, *mut c_void) -> Herr;
    type FnFopen = unsafe extern "C" fn(*const c_char, c_uint, Hid) -> Hid;
    type FnFclose = unsafe extern "C" fn(Hid) -> Herr;
    type FnGnum = unsafe extern "C" fn(Hid, *mut u64) -> Herr;
    type FnGname = unsafe extern "C" fn(Hid, u64, *mut c_char, usize) -> isize;
    type FnGopen = unsafe extern "C" fn(Hid, *const c_char, Hid) -> Hid;
    type FnGclose = unsafe extern "C" fn(Hid) -> Herr;
    type FnLexists = unsafe extern "C" fn(Hid, *const c_char, Hid) -> c_int;

    let Ok(lib) = (unsafe { Library::new(hdf5_dll) }) else {
        return false;
    };

    unsafe {
        let Ok(eget) = lib.get::<FnEget>(b"H5Eget_auto2\0") else {
            return false;
        };
        let Ok(eset) = lib.get::<FnEset>(b"H5Eset_auto2\0") else {
            return false;
        };
        let Ok(fopen) = lib.get::<FnFopen>(b"H5Fopen\0") else {
            return false;
        };
        let Ok(fclose) = lib.get::<FnFclose>(b"H5Fclose\0") else {
            return false;
        };
        let Ok(gnum) = lib.get::<FnGnum>(b"H5Gget_num_objs\0") else {
            return false;
        };
        let Ok(gname) = lib.get::<FnGname>(b"H5Gget_objname_by_idx\0") else {
            return false;
        };
        let Ok(gopen) = lib.get::<FnGopen>(b"H5Gopen2\0") else {
            return false;
        };
        let Ok(gclose) = lib.get::<FnGclose>(b"H5Gclose\0") else {
            return false;
        };
        let Ok(lexists) = lib.get::<FnLexists>(b"H5Lexists\0") else {
            return false;
        };

        let mut prev_func: *mut c_void = ptr::null_mut();
        let mut prev_data: *mut c_void = ptr::null_mut();
        eget(0, &mut prev_func, &mut prev_data);
        eset(0, ptr::null_mut(), ptr::null_mut());

        let Ok(c_path) = to_cstr(&cgns_path.to_string_lossy()) else {
            eset(0, prev_func, prev_data);
            return false;
        };
        let fid = fopen(c_path.as_ptr(), 0, 0);
        if fid < 0 {
            eset(0, prev_func, prev_data);
            return false;
        }

        let mut found = false;
        let mut obj_count: u64 = 0;
        if gnum(fid, &mut obj_count) >= 0 {
            for idx in 0..obj_count {
                let mut name_buf = [0u8; 256];
                if gname(fid, idx, name_buf.as_mut_ptr() as *mut c_char, name_buf.len()) < 0 {
                    continue;
                }
                let gid = gopen(fid, name_buf.as_ptr() as *const c_char, 0);
                if gid >= 0 {
                    if lexists(gid, b"BaseIterativeData\0".as_ptr() as *const c_char, 0) > 0 {
                        found = true;
                    }
                    gclose(gid);
                    if found {
                        break;
                    }
                }
            }
        }

        fclose(fid);
        eset(0, prev_func, prev_data);
        found
    }
}
