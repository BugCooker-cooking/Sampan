-- What a shop needs, with everything that is special about MySQL.
DROP TABLE IF EXISTS t_order_item, t_order, t_user, no_key;
DROP VIEW IF EXISTS v_paid;
SET SESSION sql_mode = '';

CREATE TABLE t_user (
  id         BIGINT UNSIGNED NOT NULL AUTO_INCREMENT COMMENT '用户编号',
  user_name  VARCHAR(64)     NOT NULL COMMENT '登录名',
  nick_name  VARCHAR(64) COMMENT '昵称; 可以为空',
  phone      CHAR(11),
  status     TINYINT(1)      NOT NULL DEFAULT 1 COMMENT '状态：1 正常 0 停用',
  level      ENUM ('normal', 'gold', 'black') NOT NULL DEFAULT 'normal',
  balance    DECIMAL(12, 2)  NOT NULL DEFAULT 0.00,
  birthday   DATE,
  profile    JSON,
  created_at DATETIME        NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TIMESTAMP(3)    NULL,
  shout      VARCHAR(70) GENERATED ALWAYS AS (UPPER(user_name)) VIRTUAL,
  PRIMARY KEY (id),
  UNIQUE KEY uk_user_name (user_name),
  KEY idx_phone (phone)
) COMMENT = '用户';

CREATE TABLE t_order (
  id       BIGINT          NOT NULL AUTO_INCREMENT,
  order_no VARCHAR(32)     NOT NULL,
  user_id  BIGINT UNSIGNED NOT NULL,
  amount   DECIMAL(12, 2)  NOT NULL,
  remark   TEXT,
  `desc`   VARCHAR(20),
  flags    BIT(8)          NOT NULL DEFAULT b'101',
  paid     BIT(1)          NOT NULL DEFAULT b'0',
  year_of  YEAR,
  raw_data BLOB,
  odd      DATETIME        NULL,
  ratio    DOUBLE,
  PRIMARY KEY (id),
  KEY idx_user_no (user_id, order_no),
  CONSTRAINT fk_order_user FOREIGN KEY (user_id) REFERENCES t_user (id)
) COMMENT = '订单';

CREATE TABLE t_order_item (
  order_id BIGINT NOT NULL,
  line_no  INT    NOT NULL,
  goods    VARCHAR(50),
  PRIMARY KEY (order_id, line_no)
);

CREATE TABLE no_key (a INT, b VARCHAR(10));
CREATE VIEW v_paid AS SELECT o.id, u.user_name, o.amount FROM t_order o JOIN t_user u ON u.id = o.user_id WHERE o.paid = 1;

INSERT INTO t_user (user_name, nick_name, phone, level, balance, birthday, profile) VALUES
  ('zhangsan', '张三', '13800000001', 'gold', 99.50, '1990-01-02', '{"city": "杭州"}'),
  ('lisi', '李四 🚣', NULL, 'normal', 0, NULL, NULL),
  ('wang\\wu', 'O''Neil', '13800000003', 'black', 12345678.90, '2000-12-31', NULL);
INSERT INTO t_order (order_no, user_id, amount, remark, `desc`, paid, year_of, raw_data, odd, ratio) VALUES
  ('A1', 1, 10.00, '第一行\n第二行', 'x', 1, 2024, x'DEADBEEF', '0000-00-00 00:00:00', 0.1),
  ('A2', 1, 20.00, NULL, NULL, 0, NULL, NULL, '2024-02-29 08:00:00', 1e20);
