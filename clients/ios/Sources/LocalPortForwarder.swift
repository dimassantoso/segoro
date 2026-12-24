@preconcurrency import Citadel
import Foundation
import NIO
import NIOSSH

/// Bidirectional byte-relay channel handler connecting a loopback socket to an SSH DirectTCPIP channel.
private final class BidirectionalRelayHandler: ChannelDuplexHandler, @unchecked Sendable {
    typealias InboundIn = ByteBuffer
    typealias OutboundIn = ByteBuffer
    typealias OutboundOut = ByteBuffer

    private weak var peer: Channel?

    init(peer: Channel?) {
        self.peer = peer
    }

    func setPeer(_ peer: Channel) {
        self.peer = peer
    }

    func channelRead(context: ChannelHandlerContext, data: NIOAny) {
        let buf = unwrapInboundIn(data)
        peer?.writeAndFlush(buf, promise: nil)
    }

    func channelInactive(context: ChannelHandlerContext) {
        peer?.close(promise: nil)
        context.fireChannelInactive()
    }

    func errorCaught(context: ChannelHandlerContext, error: Error) {
        peer?.close(promise: nil)
        context.close(promise: nil)
    }
}

/// Loopback-only (`127.0.0.1`) SSH local port forwarder (`-L local:remoteHost:remotePort`).
final class LocalPortForwarder: @unchecked Sendable {
    private var serverChannel: Channel?
    let rule: LocalForward

    init(rule: LocalForward) {
        self.rule = rule
    }

    func start(using sshClient: SSHClient) async throws {
        let rule = self.rule
        let bootstrap = ServerBootstrap(group: sshClient.eventLoop)
            .serverChannelOption(ChannelOptions.backlog, value: 32)
            .serverChannelOption(ChannelOptions.socketOption(.so_reuseaddr), value: 1)
            .childChannelInitializer { localChannel in
                let localRelay = BidirectionalRelayHandler(peer: nil)
                return localChannel.pipeline.addHandler(localRelay).flatMap {
                    let promise = localChannel.eventLoop.makePromise(of: Void.self)
                    promise.completeWithTask {
                        do {
                            let origin: SocketAddress
                            if let remote = localChannel.remoteAddress {
                                origin = remote
                            } else {
                                origin = try SocketAddress(ipAddress: "127.0.0.1", port: 0)
                            }
                            let settings = SSHChannelType.DirectTCPIP(
                                targetHost: rule.remoteHost,
                                targetPort: rule.remotePort,
                                originatorAddress: origin
                            )
                            let remoteChannel = try await sshClient.createDirectTCPIPChannel(using: settings) { ch in
                                let remoteRelay = BidirectionalRelayHandler(peer: localChannel)
                                return ch.pipeline.addHandler(remoteRelay)
                            }
                            localRelay.setPeer(remoteChannel)
                        } catch {
                            localChannel.close(promise: nil)
                            throw error
                        }
                    }
                    return promise.futureResult
                }
            }

        let bound = try await bootstrap.bind(host: "127.0.0.1", port: rule.localPort).get()
        self.serverChannel = bound
    }

    func stop() async {
        let ch = serverChannel
        serverChannel = nil
        if let ch {
            try? await ch.close()
        }
    }
}
