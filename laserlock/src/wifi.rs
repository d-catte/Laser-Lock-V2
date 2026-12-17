use core::net::Ipv4Addr;
use core::str::FromStr;
use embedded_io_async::Write;
use embassy_executor::Spawner;
use embassy_net::{Ipv4Cidr, Runner, Stack, StackResources, StaticConfigV4};
use embassy_time::{Duration, Timer};
use esp_hal::clock::CpuClock;
use esp_hal::rng::Rng;
use esp_hal::timer::timg::TimerGroup;
use esp_radio::wifi::ap::AccessPointConfig;
use esp_radio::wifi::{Config, ControllerConfig, Interface, WifiController};

macro_rules! mk_static {
    ($t:ty,$val:expr) => {{
        static STATIC_CELL: static_cell::StaticCell<$t> = static_cell::StaticCell::new();
        #[deny(unused_attributes)]
        let x = STATIC_CELL.uninit().write(($val));
        x
    }};
}

const GW_IP_ADDR_ENV: Option<&'static str> = option_env!("GATEWAY_IP");

pub async fn init_wifi(spawner: Spawner) {
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    esp_alloc::heap_allocator!(size: 72 * 1024);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    let access_point_config = Config::AccessPoint(
        AccessPointConfig::default().with_ssid("esp-radio".try_into().unwrap()),
    );

    // Set up AP
    let device = Interface::access_point();
    let controller = WifiController::new(
        peripherals.WIFI,
        ControllerConfig::default().with_initial_config(access_point_config),
    )
        .unwrap();

    // Networking configuration
    let gw_ip_addr_str = GW_IP_ADDR_ENV.unwrap_or("192.168.2.1");
    let gw_ip_addr = Ipv4Addr::from_str(gw_ip_addr_str).expect("failed to parse gateway ip");

    let config = embassy_net::Config::ipv4_static(StaticConfigV4 {
        address: Ipv4Cidr::new(gw_ip_addr, 24),
        gateway: Some(gw_ip_addr),
        dns_servers: Default::default(),
    });

    let rng = Rng::new();
    let seed = (rng.random() as u64) << 32 | rng.random() as u64;

    let (stack, runner) = embassy_net::new(
        device,
        config,
        mk_static!(StackResources<3>, StackResources::<3>::new()),
        seed,
    );

    spawner.spawn(connection(controller).unwrap());
    spawner.spawn(net_task(runner).unwrap());
    spawner.spawn(run_dhcp(stack, gw_ip_addr_str).unwrap());

    // Wait for config
    stack.wait_config_up().await;

    // Initialize TCP Socket
    let mut rx_buffer = [0u8; 2048];
    let mut tx_buffer = [0u8; 2048];
    let mut socket = embassy_net::tcp::TcpSocket::new(stack, &mut rx_buffer, &mut tx_buffer);

    // Connection timeout
    socket.set_timeout(Some(Duration::from_secs(30)));

    let mut read_buf = [0u8; 512];

    loop {
        // Wait for remote connection
        if let Err(e) = socket.accept(5000).await {
            // TCP error
            continue;
        }

        // Client connected
        loop {
            // Asynchronously read arriving chunks of data
            match socket.read(&mut read_buf).await {
                Ok(0) => {
                    // Client disconnected cleanly
                    break;
                }
                Ok(len) => {
                    // TODO Create and handle packets
                    // Read incoming packet
                    let incoming_packet = &read_buf[..len];

                    for byte in incoming_packet {
                        match byte {
                            0u8 => {
                                // TODO Signify error (Cancel previous action)
                                break;
                            }
                            1u8 => {
                                // TODO Send database index
                            }
                            2u8 => {
                                // TODO Send database

                            }
                            3u8 => {
                                // TODO Send latest logs
                            }
                            4u8 => {
                                // TODO Set to add user mode
                            }
                            // Unknown packet
                            _ => {}
                        }
                    }


                    // Write response packet
                    if let Err(e) = socket.write_all(b"EXAMPLE\n").await {
                        // Drop connection if stream fails
                        break;
                    }
                }
                Err(e) => {
                    // Unexpected dropout
                    break;
                }
            }
        }

        // Clean up resources and wait for another connection
        socket.close();
        socket.abort();
    }
}

#[embassy_executor::task]
async fn run_dhcp(stack: Stack<'static>, gw_ip_addr: &'static str) {
    use core::net::{Ipv4Addr, SocketAddrV4};
    use edge_dhcp::{
        io::{self, DEFAULT_SERVER_PORT},
        server::{Server, ServerOptions},
    };
    use edge_nal::UdpBind;
    use edge_nal_embassy::{Udp, UdpBuffers};

    let ip = Ipv4Addr::from_str(gw_ip_addr).expect("dhcp task failed to parse gw ip");
    let mut buf = [0u8; 1500];
    let mut gw_buf = [Ipv4Addr::UNSPECIFIED];

    let buffers = UdpBuffers::<3, 1024, 1024, 10>::new();
    let unbound_socket = Udp::new(stack, &buffers);
    let mut bound_socket = unbound_socket
        .bind(core::net::SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::UNSPECIFIED,
            DEFAULT_SERVER_PORT,
        )))
        .await
        .unwrap();

    loop {
        _ = io::server::run(
            &mut Server::<_, 64>::new_with_et(ip),
            &ServerOptions::new(ip, Some(&mut gw_buf)),
            &mut bound_socket,
            &mut buf,
        )
            .await;
        Timer::after(Duration::from_millis(500)).await;
    }
}

#[embassy_executor::task]
async fn connection(controller: WifiController<'static>) {
    // Handle connections
    loop {
        let ev = controller
            .wait_for_access_point_connected_event_async()
            .await;
        match ev {
            Ok(esp_radio::wifi::ap::EventInfo::Connected(info)) => {
                // Station connected
            }
            Ok(esp_radio::wifi::ap::EventInfo::Disconnected(info)) => {
                // Station disconnected
            }
            _ => (),
        }
        Timer::after(Duration::from_millis(5000)).await
    }
}

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, Interface>) {
    runner.run().await
}