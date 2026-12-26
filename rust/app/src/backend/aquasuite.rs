//! Trinh tu tat aquasuite dang chay ngam, dung chung cho ban Windows va test Linux.
//!
//! Chi nham dung 3 ten: `aquasuite.exe`, dich vu `Aqua Computer Service` va
//! `AquaComputerServiceHelper.exe`; so ten bang nhau ca ten, khong phan biet hoa thuong.
//! Trinh tu: (a) dong mem cua so aquasuite roi moi ket thuc; (b) dung dich vu qua
//! SCM (khong kill tien trinh dich vu); (c) ket thuc helper neu con.

/// Ten tien trinh cua so aquasuite.
pub const AQUASUITE_EXE: &str = "aquasuite.exe";
/// Ten dich vu Windows cua aquasuite.
pub const AQUA_SERVICE_NAME: &str = "Aqua Computer Service";
/// Ten tien trinh helper trong phien nguoi dung.
pub const AQUA_HELPER_EXE: &str = "AquaComputerServiceHelper.exe";
/// Thoi gian cho WM_CLOSE toi da (giay).
pub const GUI_CLOSE_TIMEOUT_SECS: f64 = 5.0;
/// Thoi gian cho dich vu STOPPED toi da (giay).
pub const SERVICE_STOP_TIMEOUT_SECS: f64 = 15.0;
/// Thoi gian cho xac nhan da ket thuc tien trinh sau khi terminate (giay).
pub const KILL_WAIT_SECS: f64 = 2.0;
const POLL_STEP_SECS: f64 = 0.1;

/// So ten tien trinh: phai bang nhau ca ten (khong so chuoi con), khong phan biet hoa thuong.
pub fn same_process_name(a: &str, b: &str) -> bool {
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}

/// Trang thai dich vu Windows (tu `SERVICE_STATUS.dwCurrentState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceStatus {
    /// Khong co dich vu (OpenService bao khong ton tai).
    Missing,
    /// Dich vu da dung.
    Stopped,
    /// Dang dung (`SERVICE_STOP_PENDING`).
    Stopping,
    /// Dang chay (`SERVICE_RUNNING`).
    Running,
    /// Trang thai khac (dang khoi dong, tam dung...).
    Other,
}

impl ServiceStatus {
    /// Khong co dich vu hoac da dung deu coi la dat.
    pub fn is_stopped(self) -> bool {
        matches!(self, ServiceStatus::Missing | ServiceStatus::Stopped)
    }
}

/// Cac thao tac he thong can cho trinh tu tat aquasuite (ban Windows dung Win32,
/// test Linux dung dong gia).
pub trait SuiteOps {
    /// Tien trinh co ten day du `name` (khong phan biet hoa thuong) con chay khong.
    fn process_running(&mut self, name: &str) -> bool;
    /// Gui WM_CLOSE toi cac cua so cap cao nhat cua tien trinh `name`.
    fn request_close(&mut self, name: &str) -> Result<(), String>;
    /// Ket thuc cac tien trinh co ten day du `name`.
    fn kill_processes(&mut self, name: &str) -> Result<(), String>;
    /// Doc trang thai dich vu theo ten.
    fn query_service(&mut self, name: &str) -> Result<ServiceStatus, String>;
    /// Gui lenh STOP toi dich vu.
    fn stop_service(&mut self, name: &str) -> Result<(), String>;
    /// Ngu `secs` giay.
    fn sleep(&mut self, secs: f64);
}

/// Chay dung trinh tu (a)(b)(c): dong aquasuite -> dung dich vu -> ket thuc helper.
pub fn stop_suite(ops: &mut dyn SuiteOps) -> Result<(), String> {
    // (a) aquasuite.exe: gui WM_CLOSE, cho toi da 5 s, con song moi ket thuc.
    if ops.process_running(AQUASUITE_EXE) {
        ops.request_close(AQUASUITE_EXE)?;
        wait_process_exit(ops, AQUASUITE_EXE, GUI_CLOSE_TIMEOUT_SECS);
        if ops.process_running(AQUASUITE_EXE) {
            kill_and_confirm(ops, AQUASUITE_EXE)?;
        }
    }

    // (b) Aqua Computer Service: khong co/da dung coi la dat; khong kill tien trinh dich vu.
    let status = ops.query_service(AQUA_SERVICE_NAME)?;
    if !status.is_stopped() {
        if status != ServiceStatus::Stopping {
            ops.stop_service(AQUA_SERVICE_NAME)?;
        }
        let mut waited = 0.0_f64;
        loop {
            let cur = ops.query_service(AQUA_SERVICE_NAME)?;
            if cur.is_stopped() {
                break;
            }
            if waited >= SERVICE_STOP_TIMEOUT_SECS {
                return Err(format!(
                    "Dịch vụ {AQUA_SERVICE_NAME} không dừng sau {} giây.",
                    SERVICE_STOP_TIMEOUT_SECS as i64
                ));
            }
            let step = POLL_STEP_SECS.min(SERVICE_STOP_TIMEOUT_SECS - waited);
            ops.sleep(step);
            waited += step;
        }
    }

    // (c) AquaComputerServiceHelper.exe: ket thuc neu con.
    if ops.process_running(AQUA_HELPER_EXE) {
        kill_and_confirm(ops, AQUA_HELPER_EXE)?;
    }

    Ok(())
}

/// Ket thuc `name` roi xet theo thuc te con chay hay khong. Tien trinh dang tu thoat
/// (helper thoat theo dich vu) lam TerminateProcess bao "Access denied": khong phai loi.
fn kill_and_confirm(ops: &mut dyn SuiteOps, name: &str) -> Result<(), String> {
    let killed = ops.kill_processes(name);
    wait_process_exit(ops, name, KILL_WAIT_SECS);
    if !ops.process_running(name) {
        return Ok(());
    }
    killed?;
    Err(format!("Không kết thúc được tiến trình {name}."))
}

fn wait_process_exit(ops: &mut dyn SuiteOps, name: &str, timeout: f64) {
    let mut waited = 0.0_f64;
    while ops.process_running(name) && waited < timeout {
        let step = POLL_STEP_SECS.min(timeout - waited);
        if step <= 0.0 {
            break;
        }
        ops.sleep(step);
        waited += step;
    }
}
